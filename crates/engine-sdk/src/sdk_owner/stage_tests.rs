//! A staged task hands over from its author to a new implementer once the user approved the
//! author's plan: the author ends only once it rests, the implementer starts from what Alondra
//! writes for it, and nothing reaches or relaunches the author meanwhile.
use crate::domain_runtime::DomainRuntime;
use crate::domain_store::provider_transition::Phase;
use crate::provider_transition::TransitionsOf as _;
use alondra_core::model_selection::{ModelKey, ModelProfile, TaskSelection};
use alondra_domain_model::{SpecLevel, SpecMode, ValidationItem, ValidationKind, ValidationVerdict};
use super::*;

const TOLD: &str = "Rename the release notes file.";

fn runtime(domain: &Arc<DomainRuntime>) -> Arc<dyn alondra_engine_ports::Runtime> {
    domain.clone()
}

fn gate(domain: &DomainRuntime, slots: u32) {
    domain.admission().tune(crate::admission::Tuning { spacing: 0, limit: Some(crate::admission::Limit::Fixed(slots)) });
}

fn ready(slice: &Slice, domain: &Arc<DomainRuntime>) {
    domain.enable_sdk(slice.backend.clone());
    domain.admission().ignore_mac();
    gate(domain, 6);
}

/// Every role of the task runs on Claude's fixture model, which the user chose for it.
fn on_claude() -> BTreeMap<ExecutionRole, TaskSelection> {
    let mut chosen = TaskSelection::automatic(ModelProfile::General);
    chosen.request_model(Some(ModelKey { provider: Provider::Claude, model: "claude-fixture".into() }));
    chosen.account = Some(AccountKey::native(Provider::Claude));
    TaskStages::role_selections(&chosen)
}

/// A staged task whose author asked the user to approve its plan, its turn waiting on that card.
fn presenting_its_plan(slice: &Slice) -> (Driver, String) {
    let mut accounts = alondra_core::accounts::AccountsConfig::fresh();
    accounts.connect(Provider::Claude);
    std::fs::write(alondra_core::options::path_in(&slice._home), accounts.to_toml()).unwrap();
    claude_ready(slice);
    ready(slice, &slice.domain);
    slice.run(&system(), "stages", Command::RecordTaskStages {
        task_id: TASK.into(), staged: true, reason: "It changes the release flow".into(), selections: on_claude(),
    });
    slice.asked("decide:plan")
}

/// The user approved the author's plan; the approval has not reached the author's turn yet.
fn approved_author(slice: &Slice) -> (Driver, AgentId) {
    let (driver, card) = presenting_its_plan(slice);
    slice.answer(&card, Hold::APPROVE, None).unwrap();
    let author = driver.agent().clone();
    (driver, author)
}

fn request_stage(domain: &Arc<DomainRuntime>) -> bool {
    crate::provider_transition::request_stage(&runtime(domain), &TASK.into()).unwrap()
}

async fn look(domain: &Arc<DomainRuntime>) -> Result<Phase, DomainError> {
    crate::provider_transition::advance(&runtime(domain), &TASK.into()).await
}

fn stage_steps(slice: &Slice) -> Vec<String> {
    stage_steps_in(&slice.database)
}

fn stage_steps_in(database: &std::path::Path) -> Vec<String> {
    let observer = rusqlite::Connection::open(database).unwrap();
    let mut statement = observer.prepare("SELECT phase FROM provider_transition_steps WHERE task_id=?1 ORDER BY sequence").unwrap();
    statement.query_map([TASK], |row| row.get(0)).unwrap().map(Result::unwrap).collect()
}

/// Whether the change of role's last step is committed. Once it is, a look finds no change
/// pending, whatever the published state still says.
fn finished(database: &std::path::Path) -> bool {
    stage_steps_in(database).iter().any(|step| step == "done")
}

/// The revision of the last command committed, published or not.
fn committed(database: &std::path::Path) -> u64 {
    let revision: Option<i64> = rusqlite::Connection::open(database).unwrap()
        .query_row("SELECT max(revision) FROM command_audit", [], |row| row.get(0)).unwrap();
    revision.map_or(0, |revision| u64::try_from(revision).unwrap())
}

/// Whether the change of role is done as the daemon sees it. A connection of its own sees a commit
/// before the domain publishes it, so the change is done once its last step is committed and the
/// published state holds every command committed with it.
fn handed(database: &std::path::Path, domain: &DomainRuntime) -> bool {
    let published = domain.read().state().revision;
    finished(database) && committed(database) <= published
}

fn admissions(domain: &DomainRuntime) -> usize {
    domain.state().unwrap().lifecycle_journal[&TaskId::from(TASK)].iter().filter(|record| matches!(record, LifecycleRecord::Admitted { .. })).count()
}

/// Whether the execution admitted last has ended or been stopped since.
fn ended_since_admitted(domain: &DomainRuntime) -> bool {
    domain.state().unwrap().lifecycle_journal[&TaskId::from(TASK)].iter().rev()
        .take_while(|record| !matches!(record, LifecycleRecord::Admitted { .. }))
        .any(|record| matches!(record, LifecycleRecord::HostEnded { .. } | LifecycleRecord::HostStopped { .. }))
}

/// The author's turn ended and no card holds it.
fn rests(domain: &DomainRuntime) -> bool {
    let lifecycle = Slice::lifecycle(domain);
    lifecycle.turn().is_none() && lifecycle.cards().is_empty()
}

fn held(domain: &DomainRuntime) -> (bool, bool) {
    let task = TaskId::from(TASK);
    (crate::provider_transition::holds_execution(domain, &task), crate::provider_transition::moving(domain, &task))
}

/// What the implementer was first told: the context Alondra wrote for it and its first input.
fn implementer_prompt(slice: &Slice) -> String {
    slice.prompts().into_iter().find(|prompt| prompt.contains("You are the implementer of this task"))
        .unwrap_or_else(|| panic!("the implementer is told its stage: {:?}", slice.prompts()))
}

/// The last packet an implementer of the task started from, with its first input.
fn last_implementer_prompt(slice: &Slice) -> String {
    slice.prompts().into_iter().rfind(|prompt| prompt.contains("You are the implementer of this task"))
        .unwrap_or_else(|| panic!("an implementer is told its stage: {:?}", slice.prompts().iter().map(|prompt| prompt.chars().take(200).collect::<String>()).collect::<Vec<_>>()))
}

/// A file of the task's folder in Alondra's home, which the packet names by its full path.
fn task_file(slice: &Slice, name: &str) -> std::path::PathBuf {
    slice.domain.home().join("files/tasks").join(TASK).join(name)
}

/// Wakes after every owner commit and every published change of the domain's state.
struct Changes {
    commits: tokio::sync::watch::Receiver<u64>,
    published: tokio::sync::watch::Receiver<u64>,
}

impl Changes {
    fn of(domain: &DomainRuntime) -> Self {
        Self::checking(domain, || {})
    }

    /// Also runs `check` after every owner commit, before the domain publishes it.
    fn checking(domain: &DomainRuntime, mut check: impl FnMut() + Send + 'static) -> Self {
        let (commit, commits) = tokio::sync::watch::channel(0_u64);
        domain.before_owner_publish(move || {
            check();
            commit.send_modify(|count| *count += 1);
        });
        Self { commits, published: domain.subscribe() }
    }

    async fn next(&mut self) {
        tokio::select! {
            changed = self.commits.changed() => changed.unwrap(),
            changed = self.published.changed() => changed.unwrap(),
        }
    }

    async fn until(&mut self, what: &str, done: impl Fn() -> bool) {
        let reached = async { while !done() { self.next().await } };
        if tokio::time::timeout(std::time::Duration::from_secs(60), reached).await.is_err() {
            panic!("{what} never happened");
        }
    }
}

/// The author of the task presented its plan, the user approved it, the change of role started and
/// the author's turn ended: the change of role waits only for the daemon's next look.
async fn handing_over(slice: &Slice) -> AgentId {
    let (driver, author) = approved_author(slice);
    assert!(request_stage(&slice.domain), "the approval owes the implementer");
    let mut changes = Changes::of(&slice.domain);
    slice.domain.add_sdk_owner(Owner::spawn(driver));
    changes.until("the author's rest", || rests(&slice.domain)).await;
    author
}

/// Looks at the change of role after every change, as the daemon's transition loop does, until
/// its last step is committed, then waits for the domain to publish what was committed by then.
/// A look that fails or aborts it before that step fails the test with the steps it reached.
async fn handed_over(slice: &Slice, domain: &Arc<DomainRuntime>) {
    handed_over_checking(slice, domain, Changes::of(domain)).await
}

async fn handed_over_checking(slice: &Slice, domain: &Arc<DomainRuntime>, mut changes: Changes) {
    let done = || finished(&slice.database);
    let handing = async {
        while !done() {
            let looked = look(domain).await;
            if done() { break }
            match looked {
                Ok(Phase::Aborted) => panic!("the change of role was aborted after {:?}", stage_steps(slice)),
                Ok(_) => {}
                Err(error) => panic!("the change of role stopped after {:?}: {}", stage_steps(slice), error.message),
            }
            changes.next().await;
        }
    };
    if tokio::time::timeout(std::time::Duration::from_secs(60), handing).await.is_err() {
        panic!("the change of role never ended: {:?}, {:?}", stage_steps(slice), Slice::lifecycle(&**domain).activity());
    }
    let ended = committed(&slice.database);
    changes.until("the publication of the change of role's end", || domain.read().state().revision >= ended).await;
}

/// Looks at the change of role until it stops at `stop`, past the author's drain.
async fn stopped_at(slice: &Slice, domain: &Arc<DomainRuntime>, stop: Phase) {
    let mut changes = Changes::of(domain);
    let stopped = async {
        loop {
            match look(domain).await {
                Ok(phase) if phase == stop => return,
                Ok(Phase::Draining) => changes.next().await,
                other => panic!("the change of role did not stop at {stop:?}: {other:?} after {:?}", stage_steps(slice)),
            }
        }
    };
    if tokio::time::timeout(std::time::Duration::from_secs(60), stopped).await.is_err() {
        panic!("the change of role never reached {stop:?}: {:?}", stage_steps(slice));
    }
}

#[tokio::test]
async fn a_staged_tasks_author_hands_over_to_a_new_implementer_once_it_rests() {
    let slice = Slice::new();
    let task: TaskId = TASK.into();
    let author = handing_over(&slice).await;
    handed_over(&slice, &slice.domain).await;
    assert_eq!(stage_steps(&slice), ["requested", "draining", "source_fenced", "context_ready", "target_admitted", "target_ready", "consumed", "done"]);
    let state = slice.domain.state().unwrap();
    let handed = &state.tasks[&task];
    let journal = &state.lifecycle_journal[&task];
    let ended = journal.iter().position(|record| matches!(record, LifecycleRecord::HostEnded { .. })).expect("the author's end is recorded");
    let admitted: Vec<usize> = journal.iter().enumerate().filter(|(_, record)| matches!(record, LifecycleRecord::Admitted { .. })).map(|(at, _)| at).collect();
    assert_eq!(admitted.len(), 2, "the author and then its implementer");
    assert!(admitted[1] > ended, "the implementer is admitted only once the author ended");
    assert_eq!(handed.stages.runs.iter().map(|run| run.role).collect::<Vec<_>>(), [Some(ExecutionRole::Author), Some(ExecutionRole::Implementer)]);
    assert_eq!(handed.stages.handover, None, "the implementer's admission ends the change of role");
    assert_ne!(handed.agent_id.as_ref(), Some(&author), "a new agent implements the plan");
    assert_eq!(handed.selection.as_ref().map(|selection| selection.profile), Some(ModelProfile::Implementation), "the implementer starts with its role's selection");
    assert!(handed.pending_selection.is_none());
    assert_eq!(held(&slice.domain), (false, false), "nothing holds the implementer");
    let prompt = implementer_prompt(&slice);
    let (plan, record) = (task_file(&slice, "approved-plan.md"), task_file(&slice, "task-records.md"));
    let written = std::fs::read_to_string(&plan).expect("the approved plan is written to the task's folder");
    assert!(written.contains("Change the fixture") && written.contains("Test the fixture"), "{written}");
    assert!(prompt.contains(&format!("{}: read it there before you start", plan.display())), "the implementer starts from the approved plan: {prompt}");
    assert!(!prompt.contains("Change the fixture"), "the plan goes by its path: {prompt}");
    let records = std::fs::read_to_string(&record).expect("the task's record is written to the task's folder");
    assert!(records.contains("Write the release notes"), "{records}");
    assert!(prompt.contains(&record.display().to_string()), "{prompt}");
    assert!(prompt.contains("as its implementer"), "{prompt}");
    assert!(!prompt.contains("decide:plan"), "the author's own prompt stays in its conversation: {prompt}");
    assert!(!prompt.contains(alondra_domain_model::HANDED_OVER_PLAN), "what the author was told stays in its conversation: {prompt}");
    slice.domain.stop_sdk_owners();
}

/// The owner commits the change of role's last step with the command that clears the task's
/// pending selection, and publishes that state only after: a look between the two must not read
/// the change of role as done.
#[tokio::test]
async fn a_change_of_role_reads_as_done_only_once_its_selection_is_published() {
    let slice = Slice::new();
    let task: TaskId = TASK.into();
    handing_over(&slice).await;
    let between = Arc::new(std::sync::Mutex::new(Vec::new()));
    let (database, domain, looks) = (slice.database.clone(), Arc::downgrade(&slice.domain), Arc::clone(&between));
    let changes = Changes::checking(&slice.domain, move || {
        let Some(domain) = domain.upgrade() else { return };
        let committed = stage_steps_in(&database).iter().any(|step| step == "done");
        if committed && domain.read().state().tasks[&TaskId::from(TASK)].pending_selection.is_some() {
            looks.lock().unwrap().push(handed(&database, &domain));
        }
    });
    handed_over_checking(&slice, &slice.domain, changes).await;
    let between = between.lock().unwrap().clone();
    assert!(!between.is_empty(), "the last step is committed before the selection it clears is published");
    assert!(between.iter().all(|done| !done), "a look before the publication reads the change of role as done");
    assert!(slice.domain.state().unwrap().tasks[&task].pending_selection.is_none());
    assert!(look(&slice.domain).await.is_err(), "once its last step is committed a look finds no change of role pending, so looking stops on the journal");
    slice.domain.stop_sdk_owners();
}

/// The change of role waits for the author's turn to end, and the owner that takes over the
/// author's host then hands it the user's approval so it can. The test drives the author's host by
/// hand while it looks, so the approval reaches nobody and the turn stays open for as long as it
/// looks, whatever the machine does meanwhile. The gate cannot hold it back: an approval goes on
/// with the slot its turn kept, though none is free
/// (`an_approved_plan_reaches_claude_with_no_slot_free`).
#[tokio::test]
async fn an_author_still_in_its_turn_keeps_its_host_and_hands_over_once_it_rests() {
    let slice = Slice::new();
    let (driver, author) = approved_author(&slice);
    slice.domain.sdk_owners().driven_by_hand.lock().unwrap().insert(author.clone());
    assert!(request_stage(&slice.domain));
    for _ in 0..2 {
        assert_eq!(look(&slice.domain).await.unwrap(), Phase::Draining, "the author has not ended its turn");
    }
    let lifecycle = Slice::lifecycle(&*slice.domain);
    assert!(lifecycle.turn().is_some());
    assert!(lifecycle.answer_goes_on(), "the approval has not reached the author's turn");
    assert_eq!(stage_steps(&slice), ["requested", "draining"]);
    assert!(!ended_since_admitted(&slice.domain), "its host is not stopped");
    slice.domain.sdk_owners().driven_by_hand.lock().unwrap().remove(&author);
    drop(driver);
    assert_eq!(look(&slice.domain).await.unwrap(), Phase::Draining);
    assert!(slice.domain.owns_sdk_host(&author), "the change of role takes over the author's host so its turn can end");
    handed_over(&slice, &slice.domain).await;
    assert_eq!(admissions(&slice.domain), 2);
    slice.domain.stop_sdk_owners();
}

#[tokio::test]
async fn an_author_waiting_on_its_own_question_hands_over_only_once_the_user_answers() {
    let slice = Slice::new();
    let task: TaskId = TASK.into();
    let (driver, author) = approved_author(&slice);
    slice.run(&Actor::Agent { agent_id: author.clone() }, "author-asks", Command::AskQuestion {
        attachments: vec![], interaction_id: "q-notes-format".into(), scope: Scope::Task { task_id: task.clone() }, recipient: Recipient::User,
        body: "Which format do the release notes take?".into(), blocking: true,
        options: vec![QuestionOption { id: "keep".into(), label: "Keep a Changelog".into(), description: None },
            QuestionOption { id: "plain".into(), label: "Plain list".into(), description: None }],
        card: CardSpec::new(CardKind::Decide, "Choose the release notes format").why("The plan leaves it open"),
    });
    assert!(request_stage(&slice.domain));
    let mut changes = Changes::of(&slice.domain);
    slice.domain.add_sdk_owner(Owner::spawn(driver));
    changes.until("the end of the author's turn", || Slice::lifecycle(&*slice.domain).turn().is_none()).await;
    for _ in 0..2 {
        assert_eq!(look(&slice.domain).await.unwrap(), Phase::Draining, "the author waits on the user's answer to its question");
    }
    assert!(!ended_since_admitted(&slice.domain), "its host is not stopped");
    assert!(slice.domain.owns_sdk_host(&author));
    slice.run(&user(), "answer-format", Command::AnswerQuestion {
        attachments: vec![], interaction_id: "q-notes-format".into(), option_id: "plain".into(), inputs: BTreeMap::new(),
    });
    handed_over(&slice, &slice.domain).await;
    assert_eq!(admissions(&slice.domain), 2);
    slice.domain.stop_sdk_owners();
}

#[tokio::test]
async fn a_change_of_role_survives_a_daemon_restart_after_every_step_without_a_second_implementer() {
    for died in [Phase::Draining, Phase::SourceFenced, Phase::ContextReady] {
        let slice = Slice::new();
        let task: TaskId = TASK.into();
        handing_over(&slice).await;
        *slice.domain.selection_changes().crash_at.lock().unwrap() = Some(died);
        let mut changes = Changes::of(&slice.domain);
        let crashed = async {
            loop {
                match look(&slice.domain).await {
                    Err(error) => return error,
                    Ok(Phase::Draining) => changes.next().await,
                    Ok(other) => panic!("the change of role went past {died:?} to {other:?}"),
                }
            }
        };
        let error = tokio::time::timeout(std::time::Duration::from_secs(60), crashed).await.unwrap_or_else(|_| panic!("the daemon never died at {died:?}"));
        assert_eq!(error.message, "the daemon died");
        assert_eq!(stage_steps(&slice).last().map(String::as_str), Some(died.key()), "the daemon died right after {died:?}");
        slice.domain.stop_sdk_owners();
        slice.domain.selection_changes().die();
        let domain = slice.restart();
        ready(&slice, &domain);
        handed_over(&slice, &domain).await;
        let state = domain.state().unwrap();
        assert_eq!(admissions(&domain), 2, "a restart after {died:?} starts no second implementer");
        assert_eq!(state.tasks[&task].stages.runs.iter().map(|run| run.role).collect::<Vec<_>>(), [Some(ExecutionRole::Author), Some(ExecutionRole::Implementer)]);
        domain.stop_sdk_owners();
    }
}

#[tokio::test]
async fn a_daemon_restart_between_the_approval_and_the_first_step_still_hands_over_once() {
    for requested in [false, true] {
        let slice = Slice::new();
        let task: TaskId = TASK.into();
        let (driver, _) = approved_author(&slice);
        if requested {
            assert!(request_stage(&slice.domain));
            *slice.domain.selection_changes().crash_at.lock().unwrap() = Some(Phase::Requested);
            assert_eq!(look(&slice.domain).await.unwrap_err().message, "the daemon died");
            assert_eq!(stage_steps(&slice), ["requested"]);
        }
        drop(driver);
        slice.domain.stop_sdk_owners();
        slice.domain.selection_changes().die();
        let domain = slice.restart();
        ready(&slice, &domain);
        assert_eq!(request_stage(&domain), !requested, "only a change of role that never started is started after the restart");
        handed_over(&slice, &domain).await;
        assert_eq!(admissions(&domain), 2);
        assert_eq!(domain.state().unwrap().tasks[&task].stages.runs.iter().map(|run| run.role).collect::<Vec<_>>(), [Some(ExecutionRole::Author), Some(ExecutionRole::Implementer)]);
        domain.stop_sdk_owners();
    }
}

#[tokio::test]
async fn an_author_whose_host_dies_before_its_change_of_role_starts_still_hands_over() {
    let slice = Slice::new();
    let (driver, _) = approved_author(&slice);
    slice.kill_host(&driver);
    drop(driver);
    assert!(stage_steps(&slice).is_empty(), "the host died before the change of role started");
    assert!(request_stage(&slice.domain));
    handed_over(&slice, &slice.domain).await;
    assert_eq!(admissions(&slice.domain), 2);
    assert!(implementer_prompt(&slice).contains(&task_file(&slice, "approved-plan.md").display().to_string()), "the implementer starts from the approved plan");
    assert!(std::fs::read_to_string(task_file(&slice, "approved-plan.md")).unwrap().contains("Change the fixture"));
    slice.domain.stop_sdk_owners();
}

// 27 November to 4 December: six tasks owed a change of role their account could not start yet when
// the author's host closed. Its owner could not put a host in its place, as the change of role holds
// the execution, so it gave the task up as lost: once the change of role waited on a card of its own,
// the user got a host-lost card on top of it for a host nobody was to replace.
#[tokio::test]
async fn an_author_whose_host_dies_while_it_owes_its_change_of_role_raises_no_lost_host_card() {
    let slice = Slice::new();
    let task: TaskId = TASK.into();
    let (driver, author) = approved_author(&slice);
    let group = driver.worker.host_group().unwrap();
    let mut changes = Changes::of(&slice.domain);
    let mut owner = Owner::spawn(driver);
    changes.until("the author's rest", || rests(&slice.domain)).await;
    for attempt in 1..=3 {
        slice.run(&system(), &format!("refused-{attempt}"), Command::StageHandoverFailed { task_id: task.clone(), transition: None, refused: attempt == 3 });
    }
    slice.run(&system(), "refused", Command::RaiseStartProblem { task_id: task.clone(), problem: StartProblem::StageStartRefused { role: ExecutionRole::Implementer, error: "No account can start it".into() } });
    waits_for_the_user(&slice.domain, 3);
    slice.hosts.kill(group);
    let thread = owner.thread.take().unwrap();
    let left = tokio::time::timeout(std::time::Duration::from_secs(60), alondra_core::clock::spawn_blocking(move || thread.join())).await;
    assert!(matches!(left, Ok(Ok(Ok(Ok(()))))), "the author's owner ends with its host: {left:?}");
    drop(owner);
    assert!(!slice.domain.owns_sdk_host(&author));
    assert!(open_card(&slice.domain, HOST_LOST_PREFIX).is_none(), "the change of role, not a lost host, is what the task waits for");
    waits_for_the_user(&slice.domain, 3);
    let card = slice.domain.state().unwrap().open_start_problem(&task).unwrap().id.clone();
    slice.answer(&card.0, START_RETRY, None).unwrap();
    assert!(request_stage(&slice.domain));
    handed_over(&slice, &slice.domain).await;
    assert_eq!(admissions(&slice.domain), 2);
    assert!(open_card(&slice.domain, HOST_LOST_PREFIX).is_none());
    slice.domain.stop_sdk_owners();
}

/// The change of role waits for the user: no look starts it, and its card offers to try again.
fn waits_for_the_user(domain: &Arc<DomainRuntime>, attempts: u8) {
    let state = domain.state().unwrap();
    let task: TaskId = TASK.into();
    let handover = state.tasks[&task].stages.handover.clone().expect("the task still owes its implementer");
    assert_eq!((handover.refused, handover.attempts, handover.transition), (true, attempts, None));
    let card = state.open_start_problem(&task).expect("the user is asked");
    assert!(matches!(alondra_domain_model::start_problem::from_body(&card.body), Some(StartProblem::StageStartRefused { role: ExecutionRole::Implementer, .. })), "{}", card.body);
    assert!(matches!(&card.payload, InteractionPayload::Question { options, .. }
        if options.iter().map(|option| option.id.as_str()).collect::<Vec<_>>() == [START_RETRY, START_CANCEL]), "{:?}", card.payload);
}

#[tokio::test]
async fn a_change_of_role_of_a_task_left_without_an_execution_asks_the_user() {
    let slice = Slice::new();
    let (driver, _) = approved_author(&slice);
    let mut changes = Changes::of(&slice.domain);
    slice.domain.add_sdk_owner(Owner::spawn(driver));
    changes.until("the author's rest", || rests(&slice.domain)).await;
    slice.domain.stop_sdk_owners();
    slice.run(&system(), "release", Command::ReleaseTask { task_id: TASK.into(), reason: "Its node is gone".into(), relaunch: Relaunch::ByItself, cwd: None });
    assert!(Slice::lifecycle(&*slice.domain).execution().is_none());
    slice.run(&system(), "node-closed", Command::RaiseStartProblem { task_id: TASK.into(), problem: StartProblem::NodeClosed });
    assert!(!request_stage(&slice.domain));
    let state = slice.domain.state().unwrap();
    assert!(!state.tasks[&TaskId::from(TASK)].stages.handover.as_ref().unwrap().refused, "the change of role waits while another start problem is open");
    let other = state.open_start_problem(&TASK.into()).unwrap().id.clone();
    slice.answer(&other.0, START_RETRY, None).unwrap();
    for _ in 0..2 {
        assert!(!request_stage(&slice.domain));
        waits_for_the_user(&slice.domain, 1);
    }
    assert!(stage_steps(&slice).is_empty());
    slice.domain.stop_sdk_owners();
}

// 27 November to 4 December: changes of role whose account had no session or quota left when the
// implementer was to start were refused for good, and the user got a card for a wait that ends by
// itself. They wait for an account as an automatic launch does, and start once one is back.
#[tokio::test]
async fn an_implementer_without_an_account_to_start_on_waits_for_one_without_a_card() {
    let slice = Slice::new();
    handing_over(&slice).await;
    gate(&slice.domain, 0);
    stopped_at(&slice, &slice.domain, Phase::ContextReady).await;
    let state = slice.domain.state().unwrap();
    let waiting_catalog = state.model_catalogs.iter().find(|catalog| catalog.account == AccountKey::native(Provider::Claude)).cloned().unwrap();
    let mut accounts = state.accounts.clone();
    for account in accounts.iter_mut().filter(|account| account.provider == Provider::Claude && account.id.is_default()) {
        account.state = AccountState::SignedOut;
    }
    slice.run(&system(), "sign-out", Command::RecordAccounts { accounts, reserve: state.account_reserve });
    gate(&slice.domain, 6);
    let home = slice.domain.home().to_path_buf();
    for _ in 0..2 {
        crate::admission::pass(&*slice.domain, &home).await.unwrap();
        crate::provider_transition::pass(&runtime(&slice.domain)).await;
    }
    assert_eq!(stage_steps(&slice).last().map(String::as_str), Some("context_ready"), "{:?}", stage_steps(&slice));
    let waiting = slice.domain.state().unwrap();
    let handover = waiting.tasks[&TaskId::from(TASK)].stages.handover.clone().expect("the task still owes its implementer");
    assert_eq!((handover.refused, handover.attempts), (false, 0), "a wait for an account is not an attempt");
    assert!(waiting.open_start_problem(&TASK.into()).is_none(), "nothing asks the user");
    assert_eq!(admissions(&slice.domain), 1);
    let mut accounts = waiting.accounts.clone();
    for account in accounts.iter_mut().filter(|account| account.provider == Provider::Claude && account.id.is_default()) {
        account.state = AccountState::SignedIn;
    }
    slice.run(&system(), "sign-in", Command::RecordAccounts { accounts, reserve: waiting.account_reserve });
    for _ in 0..2 {
        crate::admission::pass(&*slice.domain, &home).await.unwrap();
        crate::provider_transition::pass(&runtime(&slice.domain)).await;
    }
    assert_eq!(stage_steps(&slice).last().map(String::as_str), Some("context_ready"), "the account's models are not read yet: {:?}", stage_steps(&slice));
    slice.run(&system(), "models-read-again", Command::RecordModelCatalog { catalog: waiting_catalog });
    crate::provider_transition::pass(&runtime(&slice.domain)).await;
    crate::admission::pass(&*slice.domain, &home).await.unwrap();
    handed_over(&slice, &slice.domain).await;
    assert_eq!(admissions(&slice.domain), 2);
    assert!(slice.domain.state().unwrap().open_start_problem(&TASK.into()).is_none());
    slice.domain.stop_sdk_owners();
}

#[tokio::test]
async fn the_admission_gate_holds_the_implementers_first_turn_until_it_lets_it_through() {
    let slice = Slice::new();
    handing_over(&slice).await;
    gate(&slice.domain, 0);
    stopped_at(&slice, &slice.domain, Phase::ContextReady).await;
    assert!(ended_since_admitted(&slice.domain), "the author ended");
    assert_eq!(admissions(&slice.domain), 1, "no implementer starts while the gate has no slot for its turn");
    let mut changes = Changes::of(&slice.domain);
    for _ in 0..3 {
        let _ = look(&slice.domain).await;
        if tokio::time::timeout(std::time::Duration::from_millis(200), changes.next()).await.is_err() { break }
    }
    assert!(!stage_steps(&slice).iter().any(|step| step == "consumed"), "the implementer takes no turn while the gate has no slot: {:?}", stage_steps(&slice));
    assert!(!slice.prompts().iter().any(|prompt| prompt.contains("You are the implementer of this task")), "nothing reaches the implementer yet");
    gate(&slice.domain, 6);
    let home = slice.domain.home().to_path_buf();
    crate::admission::pass(&*slice.domain, &home).await.unwrap();
    handed_over(&slice, &slice.domain).await;
    assert_eq!(admissions(&slice.domain), 2);
    slice.domain.stop_sdk_owners();
}

#[tokio::test]
async fn nothing_reaches_or_relaunches_the_author_from_the_approval_of_its_plan_on() {
    let slice = Slice::new();
    let task: TaskId = TASK.into();
    let (driver, card) = presenting_its_plan(&slice);
    assert_eq!(held(&slice.domain), (false, false), "an author whose plan waits for the user is held by nothing");
    slice.answer(&card, Hold::APPROVE, None).unwrap();
    assert_eq!(held(&slice.domain), (true, true), "the approval holds the author's execution");
    assert!(!to_take(&*slice.domain, &slice.domain.state().unwrap(), &task), "no takeover starts the author again");
    let starts = slice.starts().len();
    retake(&*slice.domain, task.clone());
    assert!(!crate::sdk_owner::being_retaken(&*slice.domain, &task), "a retake leaves the author alone");
    crate::domain_messages::tell_sdk_node(&*slice.domain, &task, crate::node_push::ALONDRA, TOLD, "tell-author", false).unwrap();
    let mut changes = Changes::of(&slice.domain);
    slice.domain.add_sdk_owner(Owner::spawn(driver));
    changes.until("the author's rest", || rests(&slice.domain)).await;
    assert_eq!(held(&slice.domain), (true, true), "the resting author stays held until its implementer starts");
    assert_eq!(slice.starts().len(), starts, "nothing started the author again");
    assert!(!slice.prompts().iter().any(|prompt| prompt.contains(TOLD)), "what Alondra told the task waits for the implementer: {:?}", slice.prompts());
    slice.domain.stop_sdk_owners();
}

#[tokio::test]
async fn an_author_that_rested_before_its_change_of_role_started_hands_the_implementer_its_stage_not_a_reminder() {
    let slice = Slice::new();
    let (driver, _) = approved_author(&slice);
    let mut changes = Changes::of(&slice.domain);
    slice.domain.add_sdk_owner(Owner::spawn(driver));
    changes.until("the author's rest", || rests(&slice.domain)).await;
    assert!(request_stage(&slice.domain), "the change of role starts on a later look");
    handed_over(&slice, &slice.domain).await;
    let prompt = implementer_prompt(&slice);
    assert!(prompt.contains("Current input:\nCarry on with this Alondra task as its implementer"), "the implementer's first input is its stage: {prompt}");
    assert!(!prompt.contains("Your turn ended without a result"), "the reminder meant for the author never reaches the implementer: {prompt}");
    slice.domain.stop_sdk_owners();
}

// spec: stage-handover/packet/record-by-path [unit]
#[tokio::test]
async fn the_implementer_starts_from_the_tasks_record_without_a_word_of_the_authors_conversation() {
    let slice = Slice::new();
    handing_over(&slice).await;
    let said = "I will start with the refund model";
    slice.observer().execute("INSERT INTO task_context_items(task_id,generation,cursor,native_id,source,content,omitted_bytes,digest) VALUES(?1,1,1,'author-said','assistant',?2,0,zeroblob(32))",
        rusqlite::params![TASK, said]).unwrap();
    let retained: String = slice.observer().query_row("SELECT content FROM task_context_items WHERE task_id=?1 AND source='assistant' AND native_id='author-said'", [TASK], |row| row.get(0)).unwrap();
    assert_eq!(retained, said, "the author's conversation holds what it wrote");
    handed_over(&slice, &slice.domain).await;
    let prompt = implementer_prompt(&slice);
    let record = task_file(&slice, "task-records.md");
    let records = std::fs::read_to_string(&record).expect("the task's record is written to the task's folder");
    assert!(prompt.contains(&record.display().to_string()), "the packet names the record: {prompt}");
    assert!(!records.contains(said), "the record holds no word of the conversation: {records}");
    assert!(!prompt.contains(said), "the implementer never gets the author's conversation: {prompt}");
    slice.domain.stop_sdk_owners();
}

const HEAD: &str = "0123456789abcdef0123456789abcdef01234567";

/// The agent that works on the task now.
fn assigned(slice: &Slice) -> Actor {
    Actor::Agent { agent_id: slice.domain.state().unwrap().tasks[&TaskId::from(TASK)].agent_id.clone().expect("an agent works on the task") }
}

/// Specs of 172 scenarios in four feature files, 90,000 bytes in all.
fn large_specs() -> Vec<alondra_domain_model::SpecFile> {
    let filler = "and the ledger of the order keeps every refund it made, with its amount, its date and its reason ".repeat(3);
    let mut texts: Vec<String> = (0..4).map(|file| {
        let scenarios: String = (0..43).map(|at| format!(
            "\n  @id:s{file}-{at}\n  Scenario: Refund {at} of part {file}\n    Given a paid order of 30 EUR {filler}\n    When 10 EUR are refunded\n    Then the customer receives 10 EUR\n")).collect();
        format!("@spec:billing.part-{file}\nFeature: Partial refunds, part {file}\n  Part of an order comes back.\n{scenarios}")
    }).collect();
    let short = 90_000 - texts.iter().map(String::len).sum::<usize>();
    texts[3].push_str(&format!("\n#{}", " refunds".repeat(short / 8 + 1).chars().take(short - 2).collect::<String>()));
    texts.into_iter().enumerate().map(|(file, text)| alondra_domain_model::SpecFile::of(format!("specs/billing/part-{file}.feature"), Some(text.into()))).collect()
}

/// An approved plan of about 120,000 bytes.
fn large_plan() -> String {
    let paragraph = "Refunds take the order's ledger, check what is left of it, and give back up to that amount on the card the customer paid with. ".repeat(10);
    let mut plan = "# Refund part of an order\n\nRefunds change.\n\nThe user asked for it.\n\nNothing else changes.\n\n- [ ] Refund any amount up to what is left\n- [ ] Test the refunds\n\n## Details\n".to_owned();
    while plan.len() < 120_000 { plan.push_str(&format!("\n{paragraph}\n")); }
    plan
}

/// Looks at the task's `nth` change of role after every change until its last step is committed
/// and published, as `handed_over` does for the first.
async fn handed_over_nth(slice: &Slice, nth: usize) {
    let done = || stage_steps(slice).iter().filter(|step| *step == "done").count() >= nth;
    let mut changes = Changes::of(&slice.domain);
    let handing = async {
        while !done() {
            match look(&slice.domain).await {
                _ if done() => break,
                Ok(Phase::Aborted) => panic!("change of role {nth} was aborted after {:?}", stage_steps(slice)),
                Ok(_) => {}
                Err(error) => panic!("change of role {nth} stopped after {:?}: {}", stage_steps(slice), error.message),
            }
            changes.next().await;
        }
    };
    if tokio::time::timeout(std::time::Duration::from_secs(60), handing).await.is_err() {
        panic!("change of role {nth} never ended: {:?}", stage_steps(slice));
    }
    let ended = committed(&slice.database);
    changes.until("the publication of the change of role's end", || slice.domain.read().state().revision >= ended).await;
}

// spec: stage-handover/packet/large-task-hands-over [unit]
// spec: stage-handover/packet/uncommitted-specs-in-task-folder [unit]
#[tokio::test]
async fn a_task_whose_plan_and_specs_outgrew_the_old_packet_hands_over_to_its_implementer() {
    let slice = Slice::new();
    let task: TaskId = TASK.into();
    let mut accounts = alondra_core::accounts::AccountsConfig::fresh();
    accounts.connect(Provider::Claude);
    std::fs::write(alondra_core::options::path_in(&slice._home), accounts.to_toml()).unwrap();
    claude_ready(&slice);
    ready(&slice, &slice.domain);
    slice.run(&system(), "stages", Command::RecordTaskStages { task_id: task.clone(), staged: true, reason: "It changes refunds".into(), selections: on_claude() });
    let plan = large_plan();
    let specs = large_specs();
    assert_eq!((plan.len() / 1000, specs.iter().map(|file| file.text.as_ref().unwrap().len()).sum::<usize>()), (120, 90_000), "the size of the live task");
    let mut driver = slice.launch_with(&format!("decide:plan {plan}"));
    slice.run(&Actor::Agent { agent_id: driver.agent().clone() }, "specs", Command::ProposeSpecs { task_id: task.clone(), level: SpecLevel::Full, files: specs.clone(),
        check: alondra_domain_model::SpecCheck { mode: SpecMode::Uncommitted, ..Default::default() }, summary: Some(alondra_domain_model::spec_summary::SpecSummary::plain("Refunds give back what is left")) });
    slice.until(&mut driver, |slice| !Slice::open_decision_cards(&slice.domain).is_empty());
    let card = Slice::open_decision_cards(&slice.domain).remove(0);
    slice.answer(&card, Hold::APPROVE, None).unwrap();
    assert!(request_stage(&slice.domain), "the approval owes the implementer");
    let mut changes = Changes::of(&slice.domain);
    slice.domain.add_sdk_owner(Owner::spawn(driver));
    changes.until("the author's rest", || rests(&slice.domain)).await;
    handed_over_nth(&slice, 1).await;
    let items: Vec<ValidationItem> = (0..4).flat_map(|file| (0..43).map(move |at| ValidationItem {
        subject: format!("billing.part-{file}/s{file}-{at}"), kind: ValidationKind::Adequate, inputs: format!("sha256:{file}-{at}") })).collect();
    assert_eq!(items.len(), 172);
    slice.run(&assigned(&slice), "ready", Command::ReadyForValidation { pull_request: None, task_id: task.clone(), head: HEAD.into(), items: items.clone(), scope: vec![], unpassed: vec![] });
    assert!(request_stage(&slice.domain), "a validator takes over");
    handed_over_nth(&slice, 2).await;
    let validator = assigned(&slice);
    let reasoning = |at: usize| format!("The test of refund {at} never checks the refunded amount");
    for (at, item) in items.iter().take(11).enumerate() {
        slice.run(&validator, &format!("unmet-{at}"), Command::RecordValidation { task_id: task.clone(), subject: item.subject.clone(), check: item.kind,
            verdict: ValidationVerdict::Unmet, reasoning: Some(reasoning(at)), nearest_wrong: None, output: None, evidence: vec![], inputs: item.inputs.clone(), listed: None, head: None });
    }
    slice.run(&validator, "send-back", Command::EndValidation { task_id: task.clone(), findings: "11 of the 172 validations are not met".into() });
    claude_window(&slice, None, 2);
    assert!(request_stage(&slice.domain), "the work goes back to an implementer");
    handed_over_nth(&slice, 3).await;
    let state = slice.domain.state().unwrap();
    assert!(state.open_start_problem(&task).is_none(), "no start problem is raised");
    assert_eq!(state.tasks[&task].stages.role(), Some(ExecutionRole::Implementer));
    assert_eq!(state.tasks[&task].selection.as_ref().and_then(|selection| selection.effective.as_ref()).map(|model| model.model.model.as_str()), Some("claude-fixture"),
        "the implementer starts on the model with no window in its catalog");
    let prompt = last_implementer_prompt(&slice);
    for (at, item) in items.iter().enumerate().take(11) {
        assert!(prompt.contains(&item.subject) && prompt.contains(&reasoning(at)), "unmet validation {at} reaches the implementer whole: {}", prompt.chars().take(4000).collect::<String>());
    }
    assert!(prompt.len() < 60_000, "the packet no longer holds the plan or the specs: {} bytes", prompt.len());
    for spec in &specs {
        let kept = task_file(&slice, &format!("specs/{}", spec.path));
        assert_eq!(std::fs::read(&kept).unwrap_or_else(|error| panic!("{} was not written: {error}", kept.display())), spec.text.as_ref().unwrap().as_bytes(),
            "the task's folder holds {} exactly", spec.path);
        assert!(prompt.contains(&kept.display().to_string()), "the packet names {}", kept.display());
    }
    assert!(prompt.contains("do not commit them"), "the packet says not to commit the specs kept out of the repository");
    slice.domain.stop_sdk_owners();
}

// spec: stage-handover/packet/retry-after-size-refusal [unit]
#[tokio::test]
async fn trying_again_a_handover_refused_for_its_size_starts_the_implementer() {
    let slice = Slice::new();
    let task: TaskId = TASK.into();
    let (driver, _) = approved_author(&slice);
    let mut changes = Changes::of(&slice.domain);
    slice.domain.add_sdk_owner(Owner::spawn(driver));
    changes.until("the author's rest", || rests(&slice.domain)).await;
    for attempt in 1..=3 {
        slice.run(&system(), &format!("refused-{attempt}"), Command::StageHandoverFailed { task_id: task.clone(), transition: None, refused: attempt == 3 });
    }
    slice.run(&system(), "too-large", Command::RaiseStartProblem { task_id: task.clone(), problem: StartProblem::StageStartRefused { role: ExecutionRole::Implementer,
        error: "The task's context does not fit the destination model: it needs about 65643 tokens and 64000 are available".into() } });
    waits_for_the_user(&slice.domain, 3);
    assert!(!request_stage(&slice.domain), "a refused change of role waits for the user");
    let card = slice.domain.state().unwrap().open_start_problem(&task).unwrap().id.clone();
    slice.answer(&card.0, START_RETRY, None).unwrap();
    assert!(request_stage(&slice.domain), "trying again starts the change of role");
    handed_over(&slice, &slice.domain).await;
    let state = slice.domain.state().unwrap();
    assert_eq!(state.tasks[&task].stages.role(), Some(ExecutionRole::Implementer), "the implementer starts");
    assert!(state.open_start_problem(&task).is_none(), "the start problem card is no longer open");
    assert!(implementer_prompt(&slice).contains("You are the implementer of this task"));
    slice.domain.stop_sdk_owners();
}

// spec: task-flow/interrupt/sdk-agent [unit]
#[cfg(feature = "whole-engine")]
#[tokio::test]
async fn the_validator_of_a_staged_task_is_interrupted_through_alondra() {
    let slice = Slice::new();
    let task: TaskId = TASK.into();
    let (driver, _) = approved_author(&slice);
    assert!(request_stage(&slice.domain), "the approval owes the implementer");
    let mut changes = Changes::of(&slice.domain);
    slice.domain.add_sdk_owner(Owner::spawn(driver));
    changes.until("the author's rest", || rests(&slice.domain)).await;
    handed_over_nth(&slice, 1).await;
    let items = vec![ValidationItem { subject: "billing.partial/part".into(), kind: ValidationKind::Adequate, inputs: "sha256:part".into() }];
    slice.hosts.model().set_turns(alondra_claude_host_model::Turns::Played);
    slice.run(&assigned(&slice), "ready", Command::ReadyForValidation { pull_request: None, task_id: task.clone(), head: HEAD.into(), items, scope: vec![], unpassed: vec![] });
    assert!(request_stage(&slice.domain), "a validator takes over");
    handed_over_nth(&slice, 2).await;
    assert_eq!(slice.domain.state().unwrap().tasks[&task].stages.role(), Some(ExecutionRole::Validator));
    let Actor::Agent { agent_id: validator } = assigned(&slice) else { unreachable!() };
    let mut changes = Changes::of(&slice.domain);
    changes.until("the validator's turn", || Slice::lifecycle(&*slice.domain).turn().is_some()).await;
    let turn = Slice::lifecycle(&*slice.domain).turn().cloned();
    let before = subtypes(&slice.controls()).iter().filter(|subtype| **subtype == "interrupt").count();

    let body = serde_json::from_value(serde_json::json!({"node": validator.0})).unwrap();
    assert_eq!(alondra_daemon_engine::domain_orchestrator_tools::interrupt(&*slice.domain, body).unwrap(), serde_json::json!({"interrupted": validator.0}));
    changes.until("the end of the validator's turn", || Slice::lifecycle(&*slice.domain).turn().cloned() != turn).await;
    assert_eq!(subtypes(&slice.controls()).iter().filter(|subtype| **subtype == "interrupt").count(), before + 1, "the validator's host is told to interrupt its turn");
    assert_eq!(slice.domain.state().unwrap().tasks[&task].agent_id.as_ref(), Some(&validator), "the validator keeps the task");
    slice.domain.stop_sdk_owners();
}

/// A test of `billing.partial` not validated yet.
fn unvalidated(at: usize) -> ValidationItem {
    ValidationItem { subject: format!("billing.partial/s{at}"), kind: ValidationKind::Adequate, inputs: format!("sha256:{at}") }
}

/// The implementer at work, and a validator that took its round of `items` over.
async fn validating(slice: &Slice, items: Vec<ValidationItem>) -> AgentId {
    implementing(slice).await;
    claude_window(slice, None, 2);
    slice.run(&assigned(slice), "ready", Command::ReadyForValidation { pull_request: None, task_id: TASK.into(), head: HEAD.into(), items, scope: vec![], unpassed: vec![] });
    assert!(request_stage(&slice.domain), "a validator takes over");
    handed_over_nth(slice, 2).await;
    let Actor::Agent { agent_id } = assigned(slice) else { unreachable!() };
    agent_id
}

/// What a session started from, without the first input that came after it.
fn started_from(prompt: &str) -> &str {
    prompt.split_once("\n\nCurrent input:\n").unwrap_or_else(|| panic!("a session starts from what Alondra hands it: {prompt}")).0
}

fn implementer_said(slice: &Slice, said: &str) {
    slice.observer().execute("INSERT INTO task_context_items(task_id,generation,cursor,native_id,source,content,omitted_bytes,digest) VALUES(?1,2,1,'implementer-said','assistant',?2,0,zeroblob(32))",
        rusqlite::params![TASK, said]).unwrap();
}

// spec: stage-handover/validator/starts-with-a-huge-record [unit]
#[tokio::test]
async fn a_task_whose_record_no_model_holds_starts_its_validator() {
    let told = "Use cents, not floats. ";
    let slice = <Slice>::with_request_body(Default::default(), "domain.sqlite", &told.repeat(1_000_000 / told.len()));
    implementing(&slice).await;
    let mut changes = Changes::of(&slice.domain);
    for at in 0..3 {
        slice.run(&system(), &format!("told-{at}"), Command::TellNode { task_id: TASK.into(), text: told.repeat(900_000 / told.len()), from_user: false, answers: None });
        changes.until("the end of the turn the message starts", || {
            let lifecycle = Slice::lifecycle(&*slice.domain);
            lifecycle.turn().is_none() && lifecycle.pending_inputs().is_empty()
        }).await;
    }
    let state = slice.domain.state().unwrap();
    let record = crate::provider_transition::critical_context(&state.with_details_for(&TASK.into()).unwrap(), &state.tasks[&TaskId::from(TASK)]).unwrap();
    assert!(alondra_store::estimated_tokens(&record) >= 1_224_382, "{} bytes", record.len());
    let said = "The refund model is done, I only skipped the ledger";
    implementer_said(&slice, said);
    claude_window(&slice, None, 2);
    slice.run(&assigned(&slice), "ready", Command::ReadyForValidation { pull_request: None, task_id: TASK.into(), head: HEAD.into(), items: vec![unvalidated(0)], scope: vec![], unpassed: vec![] });
    assert!(request_stage(&slice.domain), "a validator takes over");
    handed_over_nth(&slice, 2).await;
    let state = slice.domain.state().unwrap();
    let task = &state.tasks[&TaskId::from(TASK)];
    assert_eq!(task.stages.role(), Some(ExecutionRole::Validator));
    assert_eq!(task.selection.as_ref().and_then(|selection| selection.effective.as_ref()).map(|model| model.model.model.as_str()), Some("claude-fixture"));
    assert!(state.open_start_problem(&TASK.into()).is_none(), "no start problem is raised");
    let prompt = last_validator_prompt(&slice);
    assert!(alondra_store::estimated_tokens(&prompt) < 10_000, "{} bytes", prompt.len());
    for never in [told.trim(), said, "task-records.md", "approved-plan.md"] {
        assert!(!prompt.contains(never), "a validator is never told «{never}»: {prompt}");
    }
    slice.domain.stop_sdk_owners();
}

/// What a validator that could run nothing says of it, 2,160 characters long.
fn nothing_ran(validator: &str) -> String {
    format!("{validator}: the simulator never boots. {}", "x".repeat(2_160)).chars().take(2_160).collect()
}

/// A round of 1,639 checks whose first validator ended it with 1,633 left to run and one explanation.
async fn left_mostly_unrun(slice: &Slice) -> Vec<ValidationItem> {
    let items: Vec<ValidationItem> = (0..1_639).map(unvalidated).collect();
    validating(slice, items.clone()).await;
    let first = assigned(slice);
    for (at, item) in items.iter().take(6).enumerate() {
        slice.run(&first, &format!("met-{at}"), Command::RecordValidation { task_id: TASK.into(), subject: item.subject.clone(), check: item.kind, verdict: ValidationVerdict::Met,
            reasoning: Some("It reads the refunded amount".into()), nearest_wrong: Some("Refunding the whole order".into()), output: None, evidence: vec![], inputs: item.inputs.clone(), listed: None, head: None });
    }
    slice.run(&first, "blocked-1", Command::EndValidation { task_id: TASK.into(), findings: nothing_ran("First") });
    items
}

// spec: stage-handover/validator/earlier-reasons-left-out [unit]
// spec: stage-handover/packet/shared-explanation-once [unit]
#[tokio::test]
async fn an_explanation_of_1633_checks_never_reaches_the_next_validator_and_reaches_the_implementer_once() {
    let slice = Slice::new();
    let task: TaskId = TASK.into();
    let items = left_mostly_unrun(&slice).await;
    assert!(request_stage(&slice.domain), "a new validator tries once more");
    handed_over_nth(&slice, 3).await;
    assert!(slice.domain.state().unwrap().open_start_problem(&task).is_none(), "no start problem is raised");
    let prompt = last_validator_prompt(&slice);
    assert!(prompt.contains("1633 of the 1639 checks of this round are left to run"), "{prompt}");
    assert!(!prompt.contains("the simulator never boots") && !prompt.contains(&"x".repeat(20)), "nothing of the explanation: {prompt}");
    slice.run(&assigned(&slice), "blocked-2", Command::EndValidation { task_id: task.clone(), findings: nothing_ran("Second") });
    assert!(request_stage(&slice.domain), "an implementer takes what could not run");
    handed_over_nth(&slice, 4).await;
    let state = slice.domain.state().unwrap();
    assert!(state.open_start_problem(&task).is_none(), "no start problem is raised");
    assert_eq!(state.tasks[&task].stages.role(), Some(ExecutionRole::Implementer));
    let prompt = last_implementer_prompt(&slice);
    assert!(prompt.len() > 64 * 1024, "the context is whole: {} bytes", prompt.len());
    assert_eq!(prompt.matches(&nothing_ran("Second")).count(), 1, "the explanation is said once");
    for item in items.iter().skip(6) {
        assert!(prompt.contains(&format!("`{}`", item.subject)), "{} is named", item.subject);
    }
    slice.domain.stop_sdk_owners();
}

// spec: stage-handover/validator/stuck-validator-tries-again [unit]
#[tokio::test]
async fn trying_again_a_validator_refused_for_its_size_starts_it() {
    let slice = Slice::new();
    let task: TaskId = TASK.into();
    left_mostly_unrun(&slice).await;
    for attempt in 1..=3 {
        slice.run(&system(), &format!("refused-{attempt}"), Command::StageHandoverFailed { task_id: task.clone(), transition: None, refused: attempt == 3 });
    }
    slice.run(&system(), "too-large", Command::RaiseStartProblem { task_id: task.clone(), problem: StartProblem::StageStartRefused { role: ExecutionRole::Validator,
        error: "The task's context does not fit the destination model: it needs about 1224382 tokens and 100000 are available".into() } });
    assert!(!request_stage(&slice.domain), "a refused change of role waits for the user");
    let card = slice.domain.state().unwrap().open_start_problem(&task).expect("the user is asked").id.clone();
    slice.answer(&card.0, START_RETRY, None).unwrap();
    assert!(request_stage(&slice.domain), "trying again starts the change of role");
    handed_over_nth(&slice, 3).await;
    let state = slice.domain.state().unwrap();
    assert_eq!(state.tasks[&task].stages.role(), Some(ExecutionRole::Validator), "the validator starts");
    assert!(state.open_start_problem(&task).is_none(), "the start problem card is no longer open");
    assert_eq!(slice.prompts().iter().filter(|prompt| prompt.contains("You are the validator of this task")).count(), 2, "a second validator is told its stage");
    slice.domain.stop_sdk_owners();
}

// spec: stage-handover/validator/conversation-refused [unit]
#[tokio::test]
async fn a_validator_is_refused_the_conversation_the_implementer_reads() {
    let slice = Slice::new();
    let reads = || {
        let Actor::Agent { agent_id } = assigned(&slice) else { unreachable!() };
        let capability = slice.domain.bind_agent(&agent_id.0).unwrap();
        slice.domain.read_current_task_context(capability.expose_for_child_environment(), &TASK.into(), None, 10)
            .map(|page| page.entries.into_iter().map(|entry| entry.item.content).collect::<Vec<_>>())
    };
    let said = "The refund model is done, I only skipped the ledger";
    implementing(&slice).await;
    implementer_said(&slice, said);
    assert!(reads().unwrap().iter().any(|content| content == said), "the implementer reads what the task retains");
    slice.run(&assigned(&slice), "ready", Command::ReadyForValidation { pull_request: None, task_id: TASK.into(), head: HEAD.into(), items: vec![unvalidated(0)], scope: vec![], unpassed: vec![] });
    assert!(request_stage(&slice.domain), "a validator takes over");
    handed_over_nth(&slice, 2).await;
    assert_eq!(reads().unwrap_err().code, "role_forbids_tool");
    slice.domain.stop_sdk_owners();
}

/// What ends a validator's session without ending its round.
#[derive(Debug, Clone, Copy)]
enum StartsAgain { OnAnotherAccount, PastItsCache, WithoutItsSession }

// spec: stage-handover/validator/every-start-the-same [unit]
#[tokio::test(flavor = "multi_thread")]
async fn a_validator_that_starts_again_gets_the_packet_of_its_round() {
    use super::release_tests::session_recovery_tests::{lose_the_transcript, work_account_too};
    use super::super::step_fixtures::release;
    let told = "Use cents, not floats";
    for happened in [StartsAgain::OnAnotherAccount, StartsAgain::PastItsCache, StartsAgain::WithoutItsSession] {
        let slice = <Slice>::with_request_body(Default::default(), "domain.sqlite", told);
        let task: TaskId = TASK.into();
        validating(&slice, vec![unvalidated(0)]).await;
        let packet = started_from(&last_validator_prompt(&slice)).to_owned();
        let (before, prompted) = (slice.starts(), slice.prompts().len());
        let (session, directory) = (before.last().unwrap()["session"].as_str().unwrap().to_owned(), before.last().unwrap()["cwd"].as_str().unwrap().to_owned());
        match happened {
            StartsAgain::OnAnotherAccount => {
                work_account_too(&slice);
                let stamp = slice.domain.state().unwrap().task_selection_stamp(&task).unwrap();
                crate::provider_transition::request_move(&*slice.domain, &user(), &task, AccountKey::parse_wire("claude/work").unwrap(), &stamp, || Ok(())).unwrap();
            }
            StartsAgain::PastItsCache => {
                within(release::close_resting_hosts(&slice.domain, &[TASK])).await;
                let requested_at = alondra_core::now_millis() - 4 * 3_600_000;
                slice.domain.contexts().handed(&task, requested_at);
                slice.domain.contexts().observed(&task, alondra_provider_contract::ContextEvent::Answered {
                    tokens: 250_000, cache: Some(std::time::Duration::from_secs(3600)), model: None, cached: Default::default() }, requested_at);
            }
            StartsAgain::WithoutItsSession => {
                within(release::close_resting_hosts(&slice.domain, &[TASK])).await;
                lose_the_transcript(&slice, std::path::Path::new(&directory), &session);
            }
        }
        release::tell(&slice, TASK, TOLD).await;
        let mut changed = slice.domain.subscribe();
        let handed = || slice.prompts().into_iter().skip(prompted).find(|prompt| prompt.contains("Current input:\n"));
        let starting = async {
            while slice.starts().len() == before.len() || handed().is_none() {
                crate::provider_transition::pass(&runtime(&slice.domain)).await;
                release::gate_look(&slice).await;
                let _ = tokio::time::timeout(std::time::Duration::from_millis(100), changed.changed()).await;
            }
        };
        if tokio::time::timeout(std::time::Duration::from_secs(60), starting).await.is_err() {
            let state = slice.domain.state().unwrap();
            let steps: Vec<(String, String)> = slice.observer().prepare("SELECT transition_id,phase FROM provider_transition_steps WHERE task_id=?1 ORDER BY sequence").unwrap()
                .query_map([TASK], |row| Ok((row.get(0)?, row.get(1)?))).unwrap().map(Result::unwrap).collect();
            panic!("{happened:?}: no new session started: starts {:?}, steps {steps:?}, new prompts {:?}, pending {:?}, start problem {:?}", slice.starts(),
                slice.prompts().into_iter().skip(prompted).map(|prompt| prompt.chars().take(300).collect::<String>()).collect::<Vec<_>>(),
                state.tasks[&task].pending_selection, state.open_start_problem(&task).map(|card| card.body.clone()));
        }
        let starts = slice.starts();
        let last = starts.last().unwrap();
        assert!(last["resume"].is_null() && last["session"].as_str() != Some(session.as_str()), "{happened:?}: a new session: {starts:?}");
        let state = slice.domain.state().unwrap();
        assert_eq!(state.tasks[&task].stages.role(), Some(ExecutionRole::Validator), "{happened:?}");
        assert!(state.open_start_problem(&task).is_none(), "{happened:?}: no start problem is raised");
        let again = handed().unwrap();
        let again = started_from(&again);
        assert_eq!(again, packet, "{happened:?}: the validator starts from the packet of round 1");
        for never in [told, "task-records.md", "conversation-", "public records"] {
            assert!(!again.contains(never), "{happened:?}: «{never}» is in what it starts from: {again}");
        }
        slice.domain.stop_sdk_owners();
    }
}

// spec: stage-handover/validator/every-start-the-same [unit]
#[tokio::test]
async fn a_validator_whose_provider_forgot_its_session_is_told_only_its_packet() {
    let slice = <Slice>::with_request_body(Default::default(), "domain.sqlite", "Use cents, not floats");
    validating(&slice, vec![unvalidated(0)]).await;
    let packet = started_from(&last_validator_prompt(&slice)).to_owned();
    let directory = slice.starts().last().unwrap()["cwd"].as_str().unwrap().to_owned();
    let told = crate::provider_transition::forgotten_session_handoff(&*slice.domain, &TASK.into(), &AccountKey::native(Provider::Claude), Some("claude-fixture"), &directory).unwrap();
    assert_eq!(told, format!("{packet}\n{}", alondra_domain_model::stage_input(ExecutionRole::Validator)));
    slice.domain.stop_sdk_owners();
}

// spec: stage-handover/budget/reported-window-used [unit]
#[tokio::test]
async fn the_window_claude_reports_is_kept_for_the_model_the_task_asked_for() {
    use alondra_engine_ports::node_reports::LiveReports as _;
    let slice = Slice::new();
    let (task, account): (TaskId, _) = (TASK.into(), AccountKey::native(Provider::Claude));
    implementing(&slice).await;
    slice.domain.contexts().observed(&task, alondra_provider_contract::ContextEvent::Answered { tokens: 9, cache: None, model: Some("claude-opus-5-5".into()), cached: Default::default() }, 1);
    let windows = vec![("claude-haiku-4-5-20251001".into(), 200_000), ("claude-opus-5-5".into(), 1_000_000)];
    alondra_engine_live::port::Port.context_observed(&*slice.domain, &task, alondra_provider_contract::ContextEvent::Windows(windows), 2);
    assert_eq!(slice.domain.contexts().reported_window(&account, "claude-fixture"), Some(1_000_000), "by the model the task runs, not the name Claude answers with");
    assert_eq!(slice.domain.contexts().reported_window(&account, "claude-opus-5-5"), None);
    slice.domain.stop_sdk_owners();
}

fn orchestrator() -> Actor {
    Actor::Orchestrator { generation: 0 }
}

fn cancel(slice: &Slice, id: &str) -> alondra_domain_model::CommandOutcome {
    slice.try_run(&orchestrator(), id, Command::CancelTask { task_id: TASK.into(), reason: None }).unwrap()
}

/// Nothing of the continued original moved: its validator is still owed, unstarted, and no card asks
/// the user about it.
fn untouched_while_continued(slice: &Slice, steps: &[String]) {
    let state = slice.domain.state().unwrap();
    let held = &state.tasks[&TaskId::from(TASK)];
    let handover = held.stages.handover.as_ref().expect("the original still owes its validator");
    assert_eq!((handover.to, handover.transition.as_ref(), handover.refused, handover.attempts), (ExecutionRole::Validator, None, false, 0));
    assert_eq!(held.pending_selection, None);
    assert!(state.open_start_problem(&TASK.into()).is_none(), "no card about the original's change of role");
    assert_eq!(stage_steps(slice), steps, "no step of a change of role ran");
}

// spec: task-flow/continuation/no-change-of-role-while-continued [unit]
#[tokio::test]
async fn the_look_for_owed_changes_of_role_skips_a_continued_original() {
    let slice = Slice::new();
    let task: TaskId = TASK.into();
    let (driver, _) = approved_author(&slice);
    assert!(request_stage(&slice.domain), "the approval owes the implementer");
    let mut changes = Changes::of(&slice.domain);
    slice.domain.add_sdk_owner(Owner::spawn(driver));
    changes.until("the author's rest", || rests(&slice.domain)).await;
    handed_over_nth(&slice, 1).await;
    let items = vec![ValidationItem { subject: "billing.partial/part".into(), kind: ValidationKind::Adequate, inputs: "sha256:part".into() }];
    slice.run(&assigned(&slice), "ready", Command::ReadyForValidation { pull_request: None, task_id: task.clone(), head: HEAD.into(), items, scope: vec![], unpassed: vec![] });
    slice.run(&orchestrator(), "continue", Command::CreateTask { priority: Default::default(), plan_items: None, continues: Some(task.clone()),
        task_id: "t-b".into(), request_id: "sdk-slice-request".into(), title: "Carry on the release notes".into(), agent_id: None, review_prs: false,
        dependencies: BTreeSet::new(), stack: None, launch: Some(LaunchPlan::new("node", slice.worktree.to_str().unwrap())) });
    let steps = stage_steps(&slice);

    crate::provider_transition::pass(&runtime(&slice.domain)).await;
    assert!(!request_stage(&slice.domain), "the original's validator is not started while t-b continues it");
    untouched_while_continued(&slice, &steps);

    slice.domain.stop_sdk_owners();
    slice.run(&system(), "release", Command::ReleaseTask { task_id: task.clone(), reason: "Its node is gone".into(), relaunch: Relaunch::ByItself, cwd: None });
    assert!(Slice::lifecycle(&*slice.domain).execution().is_none());
    crate::provider_transition::pass(&runtime(&slice.domain)).await;
    assert!(!request_stage(&slice.domain), "an original without an execution is not refused either: it is skipped");
    untouched_while_continued(&slice, &steps);
}

/// Looks at the change of role until the daemon dies right after it reached `died`.
async fn died_after(slice: &Slice, died: Phase) {
    *slice.domain.selection_changes().crash_at.lock().unwrap() = Some(died);
    let mut changes = Changes::of(&slice.domain);
    let crashed = async {
        loop {
            match look(&slice.domain).await {
                Err(error) => return error,
                Ok(Phase::Draining) => changes.next().await,
                Ok(other) => panic!("the change of role went past {died:?} to {other:?}"),
            }
        }
    };
    let error = tokio::time::timeout(std::time::Duration::from_secs(60), crashed).await.unwrap_or_else(|_| panic!("the daemon never died at {died:?}"));
    assert_eq!(error.message, "the daemon died");
    assert_eq!(stage_steps(slice).last().map(String::as_str), Some(died.key()));
    *slice.domain.selection_changes().crash_at.lock().unwrap() = None;
}

// spec: task-flow/cancel/started-change-aborted [unit]
#[tokio::test]
async fn a_cancel_aborts_a_change_of_role_in_any_phase_before_the_new_agent_is_admitted() {
    for reached in [Phase::Requested, Phase::Draining, Phase::SourceFenced, Phase::ContextReady] {
        let slice = Slice::new();
        let task: TaskId = TASK.into();
        let (driver, author) = approved_author(&slice);
        assert!(request_stage(&slice.domain));
        match reached {
            Phase::Requested => drop(driver),
            Phase::Draining => {
                drop(driver);
                gate(&slice.domain, 0);
                assert_eq!(look(&slice.domain).await.unwrap(), Phase::Draining, "the author has not ended its turn");
            }
            _ => {
                let mut changes = Changes::of(&slice.domain);
                slice.domain.add_sdk_owner(Owner::spawn(driver));
                changes.until("the author's rest", || rests(&slice.domain)).await;
                died_after(&slice, reached).await;
            }
        }
        assert_eq!(stage_steps(&slice).last().map(String::as_str), Some(reached.key()));
        cancel(&slice, &format!("cancel-{}", reached.key()));
        gate(&slice.domain, 6);
        assert_eq!(look(&slice.domain).await.unwrap(), Phase::Aborted, "at {reached:?}");
        assert_eq!(stage_steps(&slice).last().map(String::as_str), Some("aborted"));
        assert_eq!(admissions(&slice.domain), 1, "no agent is admitted after the cancel at {reached:?}");
        let state = slice.domain.state().unwrap();
        let held = &state.tasks[&task];
        assert_eq!((held.agent_id.as_ref(), held.wrap_up.close_cancelled), (Some(&author), true), "the author's node is the one Alondra closes");
        assert!(matches!(reached, Phase::Requested | Phase::Draining) || ended_since_admitted(&slice.domain), "the author's host already ended");
        assert_eq!(held.stages.handover, None);
        assert!(!request_stage(&slice.domain), "no change of role starts again");
        slice.domain.stop_sdk_owners();
    }
}

// spec: task-flow/cancel/admitted-agent-stopped [unit]
#[tokio::test]
async fn a_cancel_after_the_new_agent_was_admitted_closes_the_new_agent() {
    let slice = Slice::new();
    let task: TaskId = TASK.into();
    let author = handing_over(&slice).await;
    gate(&slice.domain, 0);
    stopped_at(&slice, &slice.domain, Phase::ContextReady).await;
    gate(&slice.domain, 6);
    let home = slice.domain.home().to_path_buf();
    crate::admission::pass(&*slice.domain, &home).await.unwrap();
    assert_eq!(look(&slice.domain).await.unwrap(), Phase::TargetAdmitted);
    let admitted = slice.domain.state().unwrap().tasks[&task].agent_id.clone().expect("the new agent");
    assert_ne!(admitted, author);
    let outcome = cancel(&slice, "cancel-admitted");
    let state = slice.domain.state().unwrap();
    assert_eq!(state.tasks[&task].ending, Some(alondra_domain_model::TaskEnding::Cancelling));
    assert_eq!((state.tasks[&task].agent_id.as_ref(), state.tasks[&task].wrap_up.close_cancelled), (Some(&admitted), true), "Alondra closes the new agent");
    assert!(outcome.effects.iter().any(|effect| matches!(effect, alondra_domain_model::DomainEffect::NotifyAgent { agent_id, .. } if *agent_id == admitted)), "{:?}", outcome.effects);
    assert_eq!(admissions(&slice.domain), 2);
    slice.domain.stop_sdk_owners();
}

// spec: task-flow/cancel/restart-keeps-cancel [unit]
#[tokio::test]
async fn a_cancel_before_a_restart_still_aborts_the_change_of_role_once_alondra_resumes_it() {
    let slice = Slice::new();
    handing_over(&slice).await;
    died_after(&slice, Phase::ContextReady).await;
    cancel(&slice, "cancel-before-restart");
    slice.domain.stop_sdk_owners();
    slice.domain.selection_changes().die();
    let domain = slice.restart();
    ready(&slice, &domain);
    assert_eq!(look(&domain).await.unwrap(), Phase::Aborted);
    assert_eq!(stage_steps(&slice).last().map(String::as_str), Some("aborted"));
    assert_eq!(admissions(&domain), 1, "no agent is admitted after the restart");
    domain.stop_sdk_owners();
}
#[path = "implementer_trial_tests.rs"]
mod implementer_trial_tests;

// ---- A new session for every round ----

const HEAD1: &str = "1111111111111111111111111111111111111111";
const HEAD2: &str = "2222222222222222222222222222222222222222";

/// The implementer the author handed over to, at work in session `s1` of the scenarios.
async fn implementing(slice: &Slice) -> AgentId {
    handing_over(slice).await;
    handed_over(slice, &slice.domain).await;
    slice.domain.state().unwrap().tasks[&TaskId::from(TASK)].agent_id.clone().expect("the implementer holds the task")
}

/// The session `agent` ran in ended for good: another agent holds the task, and no host of it
/// is left to take a message.
fn left(slice: &Slice, agent: &AgentId) {
    let state = slice.domain.state().unwrap();
    let task = &state.tasks[&TaskId::from(TASK)];
    assert_ne!(task.agent_id.as_ref(), Some(agent), "a new session holds the task");
    assert!(!slice.domain.owns_sdk_host(agent), "no host of {agent} is left to take a message");
    assert!(task.stages.runs.last().is_some_and(|run| &run.agent != agent));
    let starts = slice.starts();
    let (newest, earlier) = starts.split_last().expect("a host started");
    assert!(newest["resume"].is_null() && earlier.iter().all(|start| start["session"] != newest["session"]),
        "the new agent starts a conversation of its own instead of resuming an earlier one: {starts:?}");
}

async fn within<T>(expected: impl std::future::Future<Output = T>) -> T {
    tokio::time::timeout(std::time::Duration::from_secs(60), expected).await.expect("it happens within a minute")
}

/// The last packet a validator of the task started from, with its first input.
fn last_validator_prompt(slice: &Slice) -> String {
    slice.prompts().into_iter().rfind(|prompt| prompt.contains("You are the validator of this task"))
        .unwrap_or_else(|| panic!("a validator is told its stage: {:?}", slice.prompts().iter().map(|prompt| prompt.chars().take(200).collect::<String>()).collect::<Vec<_>>()))
}

/// Every point of the fixture's plan, done.
fn plan_done() -> Vec<ChecklistMark> {
    ["1", "2"].into_iter().map(|item| ChecklistMark { item: item.into(), evidence: vec![Evidence { kind: EvidenceKind::Commit, value: HEAD1.into(), detail: None }] }).collect()
}

fn present_pr(slice: &Slice, by: &Actor, id: &str, head: &str) -> Vec<DeliveryTarget> {
    let targets = vec![DeliveryTarget::PullRequest { pr_id: "pr-notes".into(), head: head.into() }];
    slice.run(by, id, Command::PresentResult {
        checklist: plan_done(), attachments: vec![], task_id: TASK.into(), interaction_id: id.into(), body: "The release notes are renamed".into(),
        targets: targets.clone(), is_final: true, nothing_to_review: false, card: CardSpec::delivery("Review the renamed notes", &[], true),
    });
    targets
}

/// What Alondra read of `commit` before its delivery: nothing left to validate on it.
fn read(slice: &Slice, commit: &str) {
    slice.run(&system(), &format!("reading-{commit}"), Command::RecordCommitReading { task_id: TASK.into(), reading: alondra_domain_model::CommitReading {
        commit: commit.into(), worktree: false, specs: true, owed: vec![], rejected: vec![], problems: vec![], since: Some(HEAD.into()), changed: vec![],
        base: Some(HEAD.into()), tip: Some(HEAD.into()), pr_base: Some("main".into()), default_branch: Some("main".into()), spec_changes: vec![], uncovered: vec![], uncovered_count: 0, repository: None, merged: None, shared_ledger: None } });
}

fn register_pr(slice: &Slice, head: &str) {
    slice.run(&assigned(slice), "register", Command::RegisterPr {
        task_id: TASK.into(), pr_id: "pr-notes".into(), host: "github.com".into(), repository: "example/notes".into(),
        number: 7, head: head.into(), base: "main".into(), allowed_methods: vec![MergeMethod::Squash], branch: None, worktree: None
    });
}

// spec: stage-handover/fresh-session/sent-back-new-implementer [unit]
#[tokio::test]
async fn work_a_validator_sent_back_starts_a_new_implementer_session_with_the_failed_validations_whole() {
    let slice = Slice::new();
    let task: TaskId = TASK.into();
    let s1 = implementing(&slice).await;
    let item = ValidationItem { subject: "notes.rename/title".into(), kind: ValidationKind::Adequate, inputs: "sha256:title".into() };
    slice.run(&assigned(&slice), "ready", Command::ReadyForValidation { pull_request: None, task_id: task.clone(), head: HEAD.into(), items: vec![item.clone()], scope: vec![], unpassed: vec![] });
    assert!(request_stage(&slice.domain), "a validator takes over");
    handed_over_nth(&slice, 2).await;
    let validator = assigned(&slice);
    let reasoning = "The test never reads the renamed file's title";
    slice.run(&validator, "unmet", Command::RecordValidation { task_id: task.clone(), subject: item.subject.clone(), check: item.kind, verdict: ValidationVerdict::Unmet,
        reasoning: Some(reasoning.into()), nearest_wrong: None, output: None, evidence: vec![], inputs: item.inputs.clone(), listed: None, head: None });
    slice.run(&validator, "send-back", Command::EndValidation { task_id: task.clone(), findings: "The title of the notes is not checked".into() });
    assert!(request_stage(&slice.domain), "the work goes back to an implementer");
    handed_over_nth(&slice, 3).await;
    left(&slice, &s1);
    let state = slice.domain.state().unwrap();
    assert_eq!(state.tasks[&task].stages.role(), Some(ExecutionRole::Implementer));
    assert_eq!(state.tasks[&task].stages.runs.iter().filter(|run| run.agent == s1).count(), 1, "session s1 never runs again");
    let prompt = last_implementer_prompt(&slice);
    for whole in ["The validator sent your work back (round 1)", "notes.rename/title", reasoning, "The title of the notes is not checked"] {
        assert!(prompt.contains(whole), "{whole}: {prompt}");
    }
    slice.domain.stop_sdk_owners();
}

// spec: stage-handover/fresh-session/returned-after-delivery-new-implementer [unit]
#[tokio::test]
async fn work_that_comes_back_after_its_implementer_delivered_it_starts_a_new_implementer_session() {
    let back = "Name the release in the title";
    for (instruction, merge_failure, came) in [
        (Instruction::Changes, None, "The user asked for changes on the delivered work."),
        (Instruction::Conflicts, None, "Alondra found conflicts between the delivered pull request and its base branch."),
        (Instruction::Conflicts, Some(MergeFailure { number: 7, reason: "review required".into() }), "Alondra could not merge pull request #7: review required."),
    ] {
        let slice = Slice::new();
        let task: TaskId = TASK.into();
        let s1 = implementing(&slice).await;
        register_pr(&slice, HEAD1);
        read(&slice, HEAD1);
        let targets = present_pr(&slice, &assigned(&slice), "final", HEAD1);
        let by = if instruction == Instruction::Changes { user() } else { system() };
        slice.run(&by, "back", Command::SubmitFeedback { attachments: vec![], presentation_id: "final".into(), targets, body: back.into(), instruction, merge_failure: merge_failure.clone() });
        assert!(request_stage(&slice.domain), "a new implementer takes what came back: {came}");
        handed_over_nth(&slice, 2).await;
        left(&slice, &s1);
        let state = slice.domain.state().unwrap();
        assert_eq!(state.tasks[&task].stages.role(), Some(ExecutionRole::Implementer));
        assert_eq!(state.tasks[&task].stages.handover, None);
        let prompt = last_implementer_prompt(&slice);
        assert!(prompt.contains("## Delivered work came back") && prompt.contains(came) && prompt.contains(back), "the packet says what came back: {prompt}");
        slice.domain.stop_sdk_owners();
    }
}

// spec: stage-handover/fresh-session/moved-head-new-validator [unit]
#[tokio::test]
async fn a_validator_whose_delivered_pull_request_moved_is_replaced_by_a_new_session_on_the_new_commit() {
    let slice = Slice::new();
    let task: TaskId = TASK.into();
    implementing(&slice).await;
    register_pr(&slice, HEAD1);
    let item = ValidationItem { subject: "notes.rename/title".into(), kind: ValidationKind::Suite, inputs: "sha256:title".into() };
    slice.run(&assigned(&slice), "ready", Command::ReadyForValidation { pull_request: None, task_id: task.clone(), head: HEAD.into(), items: vec![item.clone()], scope: vec![], unpassed: vec![] });
    assert!(request_stage(&slice.domain), "a validator takes over");
    handed_over_nth(&slice, 2).await;
    let v1 = slice.domain.state().unwrap().tasks[&task].agent_id.clone().unwrap();
    let validator = assigned(&slice);
    slice.run(&validator, "met", Command::RecordValidation { task_id: task.clone(), subject: item.subject.clone(), check: item.kind, verdict: ValidationVerdict::Met,
        reasoning: None, nearest_wrong: None, output: Some("test result: ok. 3 passed".into()), evidence: vec![], inputs: item.inputs.clone(), listed: None, head: None });
    read(&slice, HEAD1);
    present_pr(&slice, &validator, "validated", HEAD1);
    slice.run(&system(), "moved", Command::ObservePrState { pr_id: "pr-notes".into(), head: HEAD2.into(), base: "main".into(), state: PrState::Open, merged_head: None });
    assert!(request_stage(&slice.domain), "a new validator takes the moved commit");
    handed_over_nth(&slice, 3).await;
    left(&slice, &v1);
    let state = slice.domain.state().unwrap();
    assert_eq!(state.tasks[&task].stages.role(), Some(ExecutionRole::Validator));
    let round = state.tasks[&task].validation.current().unwrap();
    assert_eq!((round.state, round.head.as_str()), (RoundState::Validating, HEAD2), "the new validator validates commit c2");
    let prompt = last_validator_prompt(&slice);
    assert!(prompt.contains(&format!("received commit {HEAD2}")) && prompt.contains(&format!("Validate commit {HEAD2}")), "{prompt}");
    slice.domain.stop_sdk_owners();
}

// spec: stage-handover/fresh-session/unstaged-returned-new-session [unit]
#[tokio::test(flavor = "multi_thread")]
async fn delivered_work_that_comes_back_to_a_task_without_stages_starts_a_new_session_from_its_records() {
    use crate::sdk_owner::step_fixtures::release::{enable, tell};
    let slice = Slice::new();
    let task: TaskId = TASK.into();
    enable(&slice);
    claude_ready(&slice);
    slice.run(&system(), "stages", Command::RecordTaskStages { task_id: task.clone(), staged: false, reason: "Simple work".into(), selections: BTreeMap::new() });
    let mut driver = start_bound(slice.domain.clone(), &slice.backend, Launch {
        task: task.clone(), name: "Release notes".into(), directory: slice.worktree.to_str().unwrap().into(), prompt: TOLD.into(), plugin: slice.plugin.clone(),
        options: LaunchOptions { provider: Provider::Claude, model: Some("claude-fixture".into()), effort: Some("high".into()), selection: Some(super::release_tests::claude_selection()), ..LaunchOptions::default() },
        model: None, account: AccountId::default_account(),
    }, capabilities(), None, None).unwrap();
    slice.settle(&mut driver);
    let s1 = slice.starts().last().unwrap()["session"].as_str().unwrap().to_owned();
    let node = Actor::Agent { agent_id: driver.agent().clone() };
    let targets = vec![DeliveryTarget::Text { text: "The notes".into() }];
    slice.run(&node, "deliver", Command::PresentResult {
        checklist: vec![], attachments: vec![], task_id: task.clone(), interaction_id: "final".into(), body: "The release notes are renamed".into(),
        targets: targets.clone(), is_final: true, nothing_to_review: false, card: CardSpec::delivery("Review the renamed notes", &[], true),
    });
    slice.domain.add_sdk_owner(Owner::spawn(driver));
    let back = "Mention the new settings too";
    slice.run(&user(), "send-back", Command::SubmitFeedback { attachments: vec![], presentation_id: "final".into(), targets, body: back.into(), instruction: Instruction::Changes, merge_failure: None });
    assert!(slice.domain.state().unwrap().tasks[&task].stages.returned, "the changes owe a new session");
    tell(&slice, TASK, back).await;
    let mut changed = slice.domain.subscribe();
    let reached = async {
        loop {
            let open = slice.domain.store.lock_or_exit("the domain store").provider_transition(&task).unwrap().is_some();
            let pending = slice.domain.state().unwrap().tasks[&task].pending_selection.is_some();
            if !open && !pending && slice.prompts().last().is_some_and(|prompt| prompt.ends_with(back)) { break }
            if open {
                match crate::provider_transition::advance(&runtime(&slice.domain), &task).await {
                    Ok(_) => {}
                    Err(error) if error.code == "selection_transition" => {}
                    Err(error) => panic!("advancing the new session: {error:?}"),
                }
            }
            let _ = tokio::time::timeout(std::time::Duration::from_millis(100), changed.changed()).await;
        }
    };
    if tokio::time::timeout(std::time::Duration::from_secs(60), reached).await.is_err() {
        panic!("the changes never reached a session: {:?}", slice.prompts());
    }
    slice.domain.stop_sdk_owners();
    let starts = slice.starts();
    let last = starts.last().unwrap();
    assert_eq!(starts.len(), 2, "{starts:?}");
    assert!(last["resume"].is_null() && last["session"].as_str() != Some(s1.as_str()), "a new session, not s1 resumed: {starts:?}");
    let prompt = slice.prompts().last().unwrap().clone();
    assert!(prompt.contains("Work you delivered came back, so this round starts in a new session"), "{prompt}");
    assert!(prompt.contains(&task_file(&slice, "task-records.md").display().to_string()), "the new session goes on from the task's records: {prompt}");
    let state = slice.domain.state().unwrap();
    assert!(!state.tasks[&task].stages.returned, "the new session's turn took it");
}

/// The one message `outcome` tells `agent`.
fn told_to(outcome: &alondra_domain_model::CommandOutcome, agent: &AgentId) -> String {
    let told: Vec<_> = outcome.effects.iter().filter_map(|effect| match effect {
        alondra_domain_model::DomainEffect::NotifyAgent { agent_id, message, .. } if agent_id == agent => Some(message.clone()),
        _ => None,
    }).collect();
    let [message] = told.try_into().unwrap_or_else(|told| panic!("{agent} is told one message: {told:?}"));
    message
}

/// Delivers to the task's node what the domain told it, as Alondra does with a notification.
async fn deliver(slice: &Slice, id: &str, message: &str) {
    crate::domain_messages::tell_sdk_node(&*slice.domain, &TASK.into(), crate::node_push::ALONDRA, message, id, false).unwrap();
    crate::sdk_owner::step_fixtures::release::gate_look(slice).await;
}

// spec: stage-handover/fresh-session/same-round-same-session [unit]
#[tokio::test(flavor = "multi_thread")]
async fn inside_a_round_answers_messages_and_a_resume_after_a_pause_reach_the_same_session() {
    use crate::sdk_owner::step_fixtures::release::{close_resting_hosts, tell};
    let slice = Slice::new();
    let task: TaskId = TASK.into();
    let s1 = implementing(&slice).await;
    let mut changes = Changes::of(&slice.domain);
    changes.until("the implementer's rest", || rests(&slice.domain)).await;
    let session = slice.starts().last().unwrap()["session"].as_str().unwrap().to_owned();
    let generation = Slice::lifecycle(&*slice.domain).generation();
    let same = |what: &str| {
        let state = slice.domain.state().unwrap();
        assert_eq!(state.tasks[&task].agent_id.as_ref(), Some(&s1), "{what} reaches s1");
        assert!(state.tasks[&task].stages.handover.is_none() && !state.tasks[&task].stages.returned, "{what} owes no new session");
        assert_eq!(Slice::lifecycle(&*slice.domain).generation(), generation, "{what} starts no new execution");
        assert!(slice.starts().iter().skip(2).all(|start| start["session"].as_str() == Some(session.as_str())), "{what} goes on in session s1: {:?}", slice.starts());
        assert!(!request_stage(&slice.domain), "{what} owes no change of role");
    };

    slice.run(&Actor::Agent { agent_id: s1.clone() }, "implementer-asks", Command::AskQuestion {
        attachments: vec![], interaction_id: "q-notes-name".into(), scope: Scope::Task { task_id: task.clone() }, recipient: Recipient::User,
        body: "Which name do the release notes take?".into(), blocking: true,
        options: vec![QuestionOption { id: "changes".into(), label: "CHANGES.md".into(), description: None },
            QuestionOption { id: "history".into(), label: "HISTORY.md".into(), description: None }],
        card: CardSpec::new(CardKind::Decide, "Choose the release notes name").why("The plan leaves it open"),
    });
    slice.run(&user(), "answer-name", Command::AnswerQuestion { attachments: vec![], interaction_id: "q-notes-name".into(), option_id: "history".into(), inputs: BTreeMap::new() });
    tell(&slice, TASK, "The user answered: HISTORY.md").await;
    within(super::until_last_prompt_ends_with(&slice.domain, &slice.hosts, "The user answered: HISTORY.md")).await;
    same("the user's answer to its card");

    slice.task("t-other");
    slice.run(&Actor::Agent { agent_id: s1.clone() }, "implementer-waits", Command::WaitForTasks { task_id: task.clone(), tasks: BTreeSet::from(["t-other".into()]) });
    let ended = slice.try_run(&Actor::Orchestrator { generation: 0 }, "other-cancelled", Command::CancelTask { task_id: "t-other".into(), reason: Some("No longer needed".into()) }).unwrap();
    let wait_ended = told_to(&ended, &s1);
    deliver(&slice, "wait-ended", &wait_ended).await;
    within(super::until_last_prompt_ends_with(&slice.domain, &slice.hosts, &wait_ended)).await;
    same("the end of a wait");

    slice.run(&Actor::Agent { agent_id: s1.clone() }, "implementer-runs", Command::RunCommands { task_id: task.clone(), interaction_id: "t-run-1".into(),
        commands: vec![alondra_domain_model::command_runs::CommandToRun { arguments: vec!["make".into(), "lint".into()], time_limit_minutes: None }] });
    slice.run(&system(), "command-started", Command::RecordCommandStarted { task_id: task.clone(), run: "t-run-1".into(), index: 0, boot: "boot-1".into(), at_ms: 1_000 });
    let ended = slice.try_run(&system(), "command-ended", Command::RecordCommandEnded { task_id: task.clone(), run: "t-run-1".into(), index: 0,
        end: alondra_domain_model::command_runs::CommandEnd::Exited { code: 0, millis: 60_000, tail: "clean".into(), output: String::new() } }).unwrap();
    let commands_ended = told_to(&ended, &s1);
    assert!(commands_ended.contains("`make lint`: exit 0"), "{commands_ended}");
    deliver(&slice, "commands-ended", &commands_ended).await;
    within(super::until_last_prompt_ends_with(&slice.domain, &slice.hosts, &commands_ended)).await;
    same("the end of the commands it handed to Alondra");

    close_resting_hosts(&slice.domain, &[TASK]).await;
    tell(&slice, TASK, "Go on: the Mac has room again.").await;
    within(super::until_last_prompt_ends_with(&slice.domain, &slice.hosts, "Go on: the Mac has room again.")).await;
    assert_eq!(slice.starts().last().unwrap()["resume"].as_str(), Some(session.as_str()), "the host after the pause resumes s1: {:?}", slice.starts());
    same("the resume after a pause");
    slice.domain.stop_sdk_owners();
}
