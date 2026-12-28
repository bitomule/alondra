use super::*;
use alondra_domain_model::{Actor, CardSpec, ChecklistMark, Evidence, EvidenceKind, MergeMethod, PrId};

const OWN: &str = "/worktree";
const SECOND: &str = "/second";
const PARSER: &str = "owner/app#5";
const PRINTER: &str = "owner/app#6";
const IN_FULL: &str = "billing/refund-in-full [review]";

fn in_full(state: ProbataState) -> ProbataCheck { one(IN_FULL, ProbataKind::Judgment, state) }

fn id(named: &str) -> PrId { PrId(format!("github.com/{named}")) }

/// `found`, each fingerprint taken on `commit`.
fn on(commit: &str, mut found: ProbataReading) -> ProbataReading {
    for check in &mut found.checks {
        check.fingerprint = Some(format!("sha256:{}@{commit}", check.subject));
    }
    found
}

/// `owner/app#5` goes from `parser` to `main` at `c1`, in the task's main worktree, and
/// `owner/app#6` from `printer` to `parser` at `c2`, in its second one.
struct Stacked { repo: Repo, state: DomainState, c1: String, c2: String }

impl Stacked {
    fn new() -> Stacked {
        let (repo, c1) = at_c1(ProbataReading::default());
        let c2 = repo.commit('2', repo.tree(&c1).with("src/billing/printer.rs", "pub fn print() {}\n"));
        repo.check_out(&c1);
        repo.forks.lock().unwrap().insert((c1.clone(), c2.clone()), c1.clone());
        repo.origins.lock().unwrap().extend([(OWN.into(), "owner/app".into()), (SECOND.into(), "owner/app".into())]);
        repo.branches.lock().unwrap().extend([(OWN.into(), "parser".into()), (SECOND.into(), "printer".into())]);
        repo.checkouts.lock().unwrap().insert(SECOND.into(), (c2.clone(), sha('0')));
        let mut state = started(false);
        must(&mut state, node("a"), Command::ProposeSpecs { task_id: TASK.into(), level: SpecLevel::Light, files: vec![SpecFile::of(BILLING.into(), Some(REFUNDS.into()))],
            check: by_probata(), summary: Some(alondra_domain_model::spec_summary::SpecSummary::plain("Refunds give back what is left")) });
        approve_plan(&mut state);
        written(&mut state);
        let mut stacked = Stacked { repo, state, c1: c1.clone(), c2: c2.clone() };
        stacked.reads(ProbataState::Pending);
        stacked.registers("owner/app", 5, &c1, "parser", "main");
        stacked.registers("owner/app", 6, &c2, "printer", "parser");
        stacked
    }

    /// Probata reads the judgment of the rule as `state` on both commits.
    fn reads(&self, state: ProbataState) {
        for commit in [&self.c1, &self.c2] {
            self.repo.read_as(commit, on(commit, of(vec![left(ProbataState::Valid), review(state)])));
        }
    }

    fn registers(&mut self, repository: &str, number: u64, head: &str, branch: &str, base: &str) {
        must(&mut self.state, node("a"), Command::RegisterPr { task_id: TASK.into(), pr_id: id(&format!("{repository}#{number}")), host: "github.com".into(), repository: repository.into(),
            number, head: head.into(), base: base.into(), allowed_methods: vec![MergeMethod::Squash], branch: Some(branch.into()), worktree: None });
    }

    fn tips(&self) -> Tips {
        [(id(PARSER), github_base("main", sha('0'))), (id(PRINTER), github_base("parser", self.c1.clone()))].into()
    }

    /// The agent sends `command`, which Alondra stamps with what it reads and then runs.
    fn sends(&mut self, mut command: Command) -> Result<(), DomainError> {
        stamp_with(&self.repo, &CommitReadings::default(), &self.state, &mut command, &self.tips())?;
        let envelope = CommandEnvelope { protocol_version: PROTOCOL_VERSION, data_epoch: self.state.data_epoch.clone(), command_id: format!("sent-{}", self.state.revision).into(),
            expected_revision: self.state.revision, command };
        self.state.execute(&node("a"), &envelope).map(drop)
    }

    fn ready(&mut self, named: &str) -> Result<(), DomainError> {
        self.sends(Command::ReadyForValidation { pull_request: Some(named.into()), task_id: TASK.into(), head: String::new(), items: vec![], scope: vec![], unpassed: vec![] })
    }

    fn judges(&mut self, subject: &str, verdict: ValidationVerdict) -> Result<(), DomainError> {
        self.sends(Command::RecordValidation { task_id: TASK.into(), subject: subject.into(), check: ValidationKind::Judged, verdict, reasoning: Some("It gives back 12 EUR".into()),
            nearest_wrong: None, output: None, evidence: vec![], inputs: String::new(), listed: None, head: None })
    }

    fn validates(&mut self, named: &str) {
        self.ready(named).unwrap_or_else(|refused| panic!("{named}: {}", refused.message));
        self.judges(REVIEW, ValidationVerdict::Met).unwrap_or_else(|refused| panic!("{named}: {}", refused.message));
    }

    /// The agent presents both pull requests as the final result, which Alondra reads first.
    fn presents(&mut self) -> Result<(), DomainError> {
        let task_id = TaskId::from(TASK);
        let targets: Vec<DeliveryTarget> = [(PARSER, &self.c1), (PRINTER, &self.c2)].into_iter()
            .map(|(named, head)| DeliveryTarget::PullRequest { pr_id: id(named), head: head.clone() }).collect();
        if let Some(refused) = spec_checks::delivery_refusal_with(&self.repo, &self.state, &task_id, &targets) {
            return Err(refused);
        }
        for reading in spec_reading::read_delivery(&self.repo, &self.state, &task_id, &targets, &self.tips()).map_err(|unread| delivery_not_read(&unread))? {
            must(&mut self.state, Actor::System, Command::RecordCommitReading { task_id: task_id.clone(), reading });
        }
        let checklist = vec![ChecklistMark { item: "1".into(), evidence: vec![Evidence { kind: EvidenceKind::Scenario, value: "billing/refund-what-is-left".into(), detail: None }] }];
        self.sends(Command::PresentResult { attachments: vec![], task_id, interaction_id: "result-1".into(), body: "Partial refunds work".into(),
            card: CardSpec::delivery("Review the result", &targets, true), targets, is_final: true, nothing_to_review: false, checklist })
    }

    fn rounds(&self) -> &[ValidationRound] {
        &self.state.tasks[&TaskId::from(TASK)].validation.rounds
    }

    fn last(&self) -> &ValidationRound {
        self.rounds().last().expect("a round")
    }

    /// The fingerprints `subject` was recorded at, in order.
    fn recorded_at(&self, subject: &str) -> Vec<&str> {
        self.state.tasks[&TaskId::from(TASK)].validation.records.iter().filter(|record| record.subject == subject).map(|record| record.inputs.as_str()).collect()
    }

    fn elsewhere(&self) -> Option<PathBuf> {
        elsewhere_with(&self.repo, &self.state, &self.state.tasks[&TaskId::from(TASK)])
    }

    fn assert_main_worktree_unmoved(&self) {
        assert_eq!(self.repo.head_commit(Path::new(OWN)).unwrap(), self.c1, "the main worktree is still at c1");
    }
}

#[test]
fn two_pull_requests_of_a_task_are_validated_and_delivered_without_moving_its_main_worktree() {
    let mut task = Stacked::new();

    task.validates(PARSER);
    task.validates(PRINTER);
    task.reads(ProbataState::Valid);

    assert_eq!(task.presents(), Ok(()));
    assert_eq!(task.state.tasks[&TaskId::from(TASK)].final_presentation, Some("result-1".into()));
    let validated: Vec<_> = task.rounds().iter().map(|round| (round.pr.clone(), round.head.clone())).collect();
    assert_eq!(validated, [(Some(id(PARSER)), task.c1.clone()), (Some(id(PRINTER)), task.c2.clone())]);
    task.assert_main_worktree_unmoved();
}

// spec: pr-records/round-of-a-pull-request/the-round-of-the-named-pull-request-opens-on-the-commit-of-its-worktree [unit]
#[test]
fn the_round_of_the_named_pull_request_opens_on_the_commit_of_its_worktree() {
    let mut task = Stacked::new();

    task.ready(PRINTER).unwrap();

    let round = task.last();
    assert_eq!((round.pr.as_ref(), round.head.as_str(), round.state), (Some(&id(PRINTER)), task.c2.as_str(), RoundState::Validating));
    let listed: Vec<_> = round.items.iter().map(|item| (item.subject.clone(), item.inputs.clone())).collect();
    assert_eq!(listed, [(REVIEW.to_owned(), format!("sha256:{REVIEW}@{}", task.c2))]);
    assert_eq!(task.repo.compared.lock().unwrap().last(), Some(&Some(task.c1.clone())), "read against the branch it targets");
    task.assert_main_worktree_unmoved();
}

// spec: pr-records/round-of-a-pull-request/a-result-is-read-and-written-from-the-worktree-of-its-round [unit]
#[test]
fn a_result_is_read_and_written_from_the_worktree_of_its_round() {
    let mut task = Stacked::new();
    task.ready(PRINTER).unwrap();

    task.judges(REVIEW, ValidationVerdict::Met).unwrap();

    assert_eq!(task.recorded_at(REVIEW), [format!("sha256:{REVIEW}@{}", task.c2)]);
    assert_eq!(task.elsewhere(), Some(SECOND.into()), "its ledger entry is written from there");
    task.assert_main_worktree_unmoved();
}

#[test]
fn a_round_of_the_main_worktrees_pull_request_is_written_from_the_nodes_own_folder() {
    let mut task = Stacked::new();
    task.ready(PARSER).unwrap();
    assert_eq!(task.elsewhere(), None);
}

// spec: pr-records/round-of-a-pull-request/a-round-with-every-check-met-gives-way-to-the-round-of-another-pull-request [unit]
#[test]
fn a_round_with_every_check_met_gives_way_to_the_round_of_another_pull_request() {
    let mut task = Stacked::new();
    task.validates(PARSER);

    task.ready(PRINTER).unwrap();

    let [first, second] = task.rounds() else { panic!("two rounds: {:?}", task.rounds()) };
    assert_eq!((first.number, first.state.as_str(), first.items[0].state), (1, "blocked", ValidationState::Met));
    assert_eq!(task.recorded_at(REVIEW), [format!("sha256:{REVIEW}@{}", task.c1)], "its result is kept");
    assert_eq!((second.number, second.state, second.pr.as_ref(), second.head.as_str()), (2, RoundState::Validating, Some(&id(PRINTER)), task.c2.as_str()));
}

// spec: pr-records/round-of-a-pull-request/a-round-with-something-left-does-not-give-way [unit]
#[test]
fn a_round_with_something_left_does_not_give_way() {
    for verdict in [None, Some(ValidationVerdict::Unmet)] {
        let mut task = Stacked::new();
        task.repo.read_as(&task.c1, on(&task.c1, of(vec![left(ProbataState::Valid), review(ProbataState::Pending), in_full(ProbataState::Pending)])));
        task.validates(PARSER);
        if let Some(verdict) = verdict {
            task.judges(IN_FULL, verdict).unwrap();
        }

        let refused = task.ready(PRINTER);

        assert!(refused.as_ref().is_err_and(|refused| !refused.message.contains(REVIEW)), "it names only what is left: {refused:?}");
        assert_refused(refused, "validation_open", &[IN_FULL]);
        assert_eq!((task.rounds().len(), task.last().state, task.last().head.as_str()), (1, RoundState::Validating, task.c1.as_str()));
    }
}

// spec: pr-records/round-of-a-pull-request/both-pull-requests-are-delivered-together-whichever-was-validated-last [unit]
#[test]
fn both_pull_requests_are_delivered_together_whichever_was_validated_last() {
    for order in [[PARSER, PRINTER], [PRINTER, PARSER]] {
        let mut task = Stacked::new();
        for named in order {
            task.validates(named);
        }
        task.reads(ProbataState::Valid);

        assert_eq!(task.presents(), Ok(()), "{} was validated last", order[1]);
    }
}

#[test]
fn a_file_changed_after_the_round_of_its_pull_request_still_holds_the_delivery() {
    for order in [[PARSER, PRINTER], [PRINTER, PARSER]] {
        let mut task = Stacked::new();
        for named in order {
            task.validates(named);
        }
        let c3 = sha('3');
        let later = task.repo.tree(&task.c2).with("Cargo.lock", "version = 5\n");
        task.repo.commits.lock().unwrap().insert(c3.clone(), later);
        task.repo.checkouts.lock().unwrap().insert(SECOND.into(), (c3.clone(), sha('0')));
        task.repo.forks.lock().unwrap().insert((task.c1.clone(), c3.clone()), task.c1.clone());
        must(&mut task.state, Actor::System, Command::ObservePrState { pr_id: id(PRINTER), head: c3.clone(), base: "parser".into(), state: alondra_domain_model::PrState::Open, merged_head: None });
        task.c2 = c3;
        task.reads(ProbataState::Valid);

        assert_refused(task.presents(), "changed_after_validation", &["Cargo.lock"]);
    }
}

// spec: pr-records/round-of-a-pull-request/a-pull-request-the-task-cannot-validate-is-refused-and-opens-no-round [unit]
#[test]
fn a_pull_request_the_task_cannot_validate_is_refused_and_opens_no_round() {
    let mut task = Stacked::new();
    task.registers("owner/lib", 2, &sha('a'), "parse", "main");
    task.repo.branches.lock().unwrap().insert(SECOND.into(), "another".into());
    task.repo.checkouts.lock().unwrap().insert(SECOND.into(), (sha('0'), sha('0')));

    for (named, code) in [("owner/app#9", "pr_not_open"), ("owner/lib#2", "pr_of_other_repository"), (PRINTER, "commit_not_checked_out")] {
        assert_refused(task.ready(named), code, &[named]);
        assert!(task.rounds().is_empty(), "no round opens for {named}");
    }
}

// spec: pr-records/round-of-a-pull-request/a-round-stored-before-rounds-named-their-pull-request-still-reads [unit]
#[test]
fn a_round_stored_before_rounds_named_their_pull_request_still_reads() {
    let mut task = Stacked::new();
    task.ready(PARSER).unwrap();
    let mut stored = serde_json::to_value(task.last()).unwrap();
    assert!(stored.as_object_mut().unwrap().remove("pr").is_some(), "the round names its pull request: {stored}");
    let read: ValidationRound = serde_json::from_value(stored).expect("a round stored without its pull request");
    assert_eq!(read.pr, None);
    *task.state.tasks.get_mut(&TaskId::from(TASK)).unwrap().validation.rounds.last_mut().unwrap() = read;

    task.judges(REVIEW, ValidationVerdict::Met).unwrap();

    assert_eq!(task.recorded_at(REVIEW), [format!("sha256:{REVIEW}@{}", task.c1)]);
    assert_eq!(task.elsewhere(), None, "read in the main worktree");
}
