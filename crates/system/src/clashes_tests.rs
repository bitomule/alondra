use super::*;
use crate::probata_reading::tests::{commit, git, write};
use crate::test_support::Directory;
use alondra_domain_model::{
    Actor, Command, CommandEnvelope, DomainState, LaunchPlan, NodeEvent, PROTOCOL_VERSION, Pause, PauseCleanup, PauseReason,
    Task, TaskWorktree, WorktreeEnd, WorktreeOrigin,
};
use alondra_domain_rules::Apply as _;
use anyhow::Result;
use std::sync::atomic::{AtomicBool, Ordering};

const FILE: &str = "src/refunds.rs";

#[derive(Default)]
struct Log {
    told: Mutex<Vec<(String, String, Clashed, bool)>>,
}

impl NoticeLog for Log {
    fn known(&self, _: &str, _: &str) -> Result<Vec<String>> { Ok(Vec::new()) }
    fn claim(&self, _: &Session, _: &str, _: &[String]) -> Result<Vec<String>> { Ok(Vec::new()) }
    fn checkout(&self, _: &str, _: &str) -> Result<Option<String>> { Ok(None) }
    fn save_checkout(&self, _: &str, _: &str, _: &str) -> Result<()> { Ok(()) }
    fn forget(&self, session: &str, agent: &str) -> Result<()> {
        for told in locked(&self.told).iter_mut().filter(|told| told.0 == session && told.1 == agent) {
            told.3 = true;
        }
        Ok(())
    }
    fn clashes_known(&self, session: &str, agent: &str) -> Result<Vec<Clashed>> {
        Ok(locked(&self.told).iter().filter(|(s, a, _, forgotten)| s == session && a == agent && !forgotten).map(|told| told.2.clone()).collect())
    }
    fn claim_clashes(&self, session: &Session, agent: &str, clashes: &[Clashed]) -> Result<Vec<Clashed>> {
        let known = self.clashes_known(&session.session, agent)?;
        let claimed: Vec<Clashed> = clashes.iter().filter(|clash| !known.contains(clash)).cloned().collect();
        locked(&self.told).extend(claimed.iter().map(|clash| (session.session.clone(), agent.to_owned(), clash.clone(), false)));
        Ok(claimed)
    }
}

fn lines(changed: &[(usize, &str)]) -> String {
    (1..=200).map(|n| format!("{}\n", changed.iter().find(|(line, _)| *line == n).map_or_else(|| format!("line {n}"), |(_, text)| (*text).to_owned()))).collect()
}

fn task(id: &str, title: &str) -> Task {
    serde_json::from_value(serde_json::json!({
        "id": id, "request_id": "r", "agent_id": "c", "title": title, "state": "running", "revision": 1,
        "started": true, "review_prs": false, "created_revision": 0, "pending_user_inputs": [], "final_presentation": null, "pr_id": null,
        "dependencies": [], "stack": null, "documents": {}, "archived": false, "model": null,
    })).unwrap()
}

/// A repository with a remote base, and a worktree per task on a branch that left it.
struct Repository {
    dir: Directory,
    root: PathBuf,
    state: DomainState,
    clashes: Clashes,
    log: Arc<Log>,
}

impl Repository {
    fn new() -> Self {
        Self::with(Clashes::waiting(Duration::from_secs(120), None))
    }

    fn with(clashes: Clashes) -> Self {
        let dir = Directory::new();
        let root = dir.join("repo");
        std::fs::create_dir_all(&root).unwrap();
        git(&root, &["init", "-q", "-b", "main"]);
        write(&root, FILE, &lines(&[]));
        write(&root, "src/invoices.rs", &lines(&[]));
        write(&root, "docs/flow.png", "\0first\n");
        write(&root, "Cargo.lock", &lines(&[]));
        let head = commit(&root, "Start");
        git(&root, &["update-ref", "refs/remotes/origin/main", &head]);
        let root = root.canonicalize().unwrap();
        Self { dir, root, state: DomainState::new("epoch"), clashes, log: Arc::default() }
    }

    fn tree(&self, id: &str) -> PathBuf {
        self.dir.canonicalize().unwrap().join(id)
    }

    fn add(&mut self, id: &str, title: &str) -> PathBuf {
        let tree = self.tree(id);
        git(&self.root, &["worktree", "add", "-q", "-b", id, tree.to_str().unwrap(), "main"]);
        self.state.tasks.insert(id.into(), task(id, title));
        self.holds(id, &tree);
        tree
    }

    fn holds(&mut self, id: &str, tree: &Path) {
        let worktree = TaskWorktree { origin: WorktreeOrigin::Task, branch: Some(id.into()), discard: false, end: None };
        self.state.tasks.get_mut(&id.into()).unwrap().worktrees.insert(tree.to_str().unwrap().into(), worktree);
    }

    fn two() -> Self {
        let mut repository = Self::new();
        repository.add("t1", "Refund limits");
        repository.add("t2", "Refund dates");
        repository
    }

    fn set(&self, id: &str, file: &str, changed: &[(usize, &str)]) {
        write(&self.tree(id), file, &lines(changed));
    }

    fn ask(&self, task: &str, event: NoticeEvent, agent: Option<&str>, session: &str) -> Answer {
        let asked = Asked { event, agent: agent.map(str::to_owned), cwd: self.tree(task), later: false };
        let session = Session { session: session.into(), task: task.into() };
        self.clashes.notice(Arc::new(self.state.clone()), &session, asked, self.log.clone())
    }

    fn ran(&self, task: &str) -> Option<String> {
        let answer = self.ask(task, NoticeEvent::Ran, None, task);
        assert_eq!(answer.problem, None);
        answer.notice
    }
}

fn names(notice: &Option<String>, parts: &[&str]) -> bool {
    notice.as_deref().is_some_and(|text| parts.iter().all(|part| text.contains(part)))
}

// spec: clash-notice/clash/the-same-line-changed-in-two-tasks-is-a-clash-committed-or-not
#[test]
fn the_same_line_changed_in_two_tasks_clashes_committed_or_not() {
    for (first, second) in [(true, true), (true, false), (false, true), (false, false)] {
        let repository = Repository::two();
        repository.set("t1", FILE, &[(50, "one")]);
        repository.set("t2", FILE, &[(50, "two")]);
        for (id, committed) in [("t1", first), ("t2", second)] {
            if committed {
                commit(&repository.tree(id), "Change");
            }
        }
        let notice = repository.ran("t2");
        assert!(names(&notice, &["Refund limits", FILE]), "{first} {second}: {notice:?}");
    }
}

// spec: clash-notice/clash/changes-git-can-join-are-no-clash
#[test]
fn changes_git_can_join_are_no_clash() {
    for (line, text) in [(120, "two"), (50, "one")] {
        let repository = Repository::two();
        repository.set("t1", FILE, &[(50, "one")]);
        repository.set("t2", FILE, &[(line, text)]);
        assert_eq!(repository.ran("t2"), None, "{line} {text}");
    }
}

#[test]
fn lines_next_to_each_other_are_a_clash() {
    let repository = Repository::two();
    repository.set("t1", FILE, &[(50, "one")]);
    repository.set("t2", FILE, &[(51, "two")]);
    assert!(names(&repository.ran("t2"), &["Refund limits", FILE]));
}

// spec: clash-notice/clash/a-file-git-cannot-join-whole-is-a-clash
#[test]
fn a_file_git_cannot_join_whole_is_a_clash() {
    let changed = lines(&[(50, "one")]);
    let other = lines(&[(50, "two")]);
    for (file, first, second) in [
        (FILE, None, Some(other.as_str())),
        (FILE, Some(changed.as_str()), None),
        ("src/limits.rs", Some("one\n"), Some("two\n")),
        ("docs/flow.png", Some("\0second\n"), Some("\0third\n")),
    ] {
        let repository = Repository::two();
        for (id, text) in [("t1", first), ("t2", second)] {
            match text {
                Some(text) => write(&repository.tree(id), file, text),
                None => std::fs::remove_file(repository.tree(id).join(file)).unwrap(),
            }
        }
        let notice = repository.ran("t2");
        assert!(names(&notice, &["Refund limits", file]), "{file}: {notice:?}");
    }
}

// spec: clash-notice/clash/what-came-from-main-is-not-laid-on-the-other-task
#[test]
fn what_came_from_main_is_not_laid_on_the_other_task() {
    let repository = Repository::two();
    write(&repository.root, FILE, &lines(&[(50, "main")]));
    let newer = commit(&repository.root, "Newer main");
    git(&repository.root, &["update-ref", "refs/remotes/origin/main", &newer]);
    let first = repository.tree("t1");
    git(&first, &["rebase", "-q", "main"]);
    repository.set("t1", FILE, &[(50, "main"), (120, "one")]);
    repository.set("t2", FILE, &[(50, "two")]);
    assert_eq!(repository.ran("t2"), None);
    assert_eq!(repository.ran("t1"), None);
}

// spec: clash-notice/clash/files-a-program-writes-are-left-out
#[test]
fn files_a_program_writes_are_left_out() {
    let repository = Repository::two();
    let settings = "format = 2\n\n[specs]\nenabled = true\nengine = 'probata'\nignore = [\"gen/**\"]\n";
    let files = ["Cargo.lock", "web/yarn.lock", "specs/ledger/refunds/unit.toml", "gen/table.rs", "src/marked.rs", "src/derived.rs"];
    for id in ["t1", "t2"] {
        let tree = repository.tree(id);
        write(&tree, "alondra.toml", settings);
        write(&tree, ".gitattributes", "src/marked.rs linguist-generated\nsrc/derived.rs alondra-derived\n");
        for file in files {
            write(&tree, file, &format!("{id}\n"));
        }
    }
    let notice = repository.ran("t2").unwrap_or_default();
    for file in files {
        assert!(!notice.contains(file), "{file} is in {notice}");
    }
}

// spec: clash-notice/clash/a-project-without-specs-has-the-notice-too
#[test]
fn a_project_without_specs_has_the_notice_too() {
    let repository = Repository::two();
    assert!(!repository.root.join("alondra.toml").exists());
    repository.set("t1", FILE, &[(50, "one")]);
    repository.set("t2", FILE, &[(50, "two")]);
    let edited = repository.ask("t2", NoticeEvent::Edited { files: vec![repository.tree("t2").join(FILE)] }, None, "t2");
    assert!(names(&edited.notice, &["Refund limits", FILE]), "{edited:?}");
}

fn clashing() -> Repository {
    let repository = Repository::two();
    repository.set("t1", FILE, &[(50, "one")]);
    repository.set("t2", FILE, &[(50, "two")]);
    repository
}

// spec: clash-notice/never-holds/a-look-that-takes-longer-than-3-seconds-is-left-for-the-next-change
// spec: clash-notice/never-holds/each-clash-told-is-recorded-once-in-its-task
#[test]
fn a_slow_look_is_left_for_the_next_change() {
    assert_eq!(Clashes::default().0.limit, Duration::from_secs(3));
    let (release, wait) = std::sync::mpsc::channel::<()>();
    let (ended, end) = std::sync::mpsc::channel::<()>();
    let (wait, first) = (Mutex::new(wait), AtomicBool::new(true));
    let before: BeforeCompare = Box::new(move || {
        if first.swap(false, Ordering::SeqCst) {
            locked(&wait).recv().unwrap();
            ended.send(()).unwrap();
        }
    });
    let mut repository = Repository::with(Clashes::waiting(LIMIT, Some(before)));
    repository.add("t1", "Refund limits");
    repository.add("t2", "Refund dates");
    repository.set("t1", FILE, &[(50, "one")]);
    repository.set("t2", FILE, &[(50, "two")]);
    let slow = repository.ask("t2", NoticeEvent::Ran, None, "t2");
    assert_eq!(slow.notice, None);
    assert_eq!(slow.problem.as_deref(), Some("clash notice: session t2: the look timed out"));
    release.send(()).unwrap();
    end.recv().unwrap();
    assert!(locked(&repository.log.told).is_empty(), "a notice that did not arrive is not recorded");
    assert!(names(&repository.ask("t2", NoticeEvent::Ran, None, "t2").notice, &[FILE]));
}

// spec: clash-notice/never-holds/a-task-that-cannot-be-read-does-not-hide-the-others
#[test]
fn a_task_that_cannot_be_read_does_not_hide_the_others() {
    let mut repository = clashing();
    repository.add("t3", "Refund reasons");
    repository.set("t3", FILE, &[(50, "three")]);
    let broken = repository.tree("t1");
    let pointer = std::fs::read_to_string(broken.join(".git")).unwrap();
    let records = PathBuf::from(pointer.trim().strip_prefix("gitdir: ").unwrap());
    std::fs::write(records.join("HEAD"), "broken\n").unwrap();
    let answer = repository.ask("t2", NoticeEvent::Ran, None, "t2");
    assert!(names(&answer.notice, &["Refund reasons"]) && !names(&answer.notice, &["Refund limits"]), "{answer:?}");
    let problem = answer.problem.unwrap();
    assert!(problem.lines().count() == 1 && problem.contains("task t1: "), "{problem}");
}

fn ran_at(tree: &Path) -> usize {
    let tree = tree.parent().unwrap();
    crate::git_run::RAN.lock().unwrap_or_else(std::sync::PoisonError::into_inner).iter().filter(|(dir, _)| dir.starts_with(tree)).count()
}

// spec: clash-notice/never-holds/nothing-new-compares-nothing
#[test]
fn nothing_new_compares_nothing() {
    let files: Vec<String> = (0..40).map(|n| format!("src/many_{n}.rs")).collect();
    let steady = |others: usize| {
        let mut repository = Repository::new();
        repository.add("t2", "Refund dates");
        for n in 0..others {
            repository.add(&format!("o{n}"), "Other");
        }
        for id in (0..others).map(|n| format!("o{n}")).chain(["t2".to_owned()]) {
            for file in &files {
                write(&repository.tree(&id), file, &format!("{id}\n"));
            }
        }
        repository.ran("t2");
        let (compared, ran) = (repository.clashes.compared(), ran_at(&repository.root));
        for _ in 0..20 {
            repository.ran("t2");
        }
        assert_eq!(repository.clashes.compared(), compared);
        ran_at(&repository.root) - ran
    };
    let alone = steady(0);
    assert!(steady(10) <= alone);
}

// spec: clash-notice/never-holds/only-files-both-tasks-changed-are-compared
#[test]
fn only_files_both_tasks_changed_are_compared() {
    let repository = Repository::two();
    for (id, own) in [("t1", "one"), ("t2", "two")] {
        for n in 0..38 {
            write(&repository.tree(id), &format!("src/{own}_{n}.rs"), "own\n");
        }
        repository.set(id, FILE, &[(50, own)]);
        repository.set(id, "src/invoices.rs", &[(60, own)]);
    }
    repository.ran("t2");
    assert_eq!(repository.clashes.compared(), 2);
}

// spec: clash-notice/never-holds/looking-changes-nothing
#[test]
fn looking_changes_nothing() {
    let repository = clashing();
    write(&repository.tree("t1"), "src/new.rs", "one\n");
    write(&repository.tree("t2"), "src/new.rs", "two\n");
    let held = |id: &str| {
        let tree = repository.tree(id);
        let index = git(&tree, &["rev-parse", "--path-format=absolute", "--git-path", "index"]);
        (std::fs::read(index).unwrap(), git(&tree, &["for-each-ref"]), std::fs::read(tree.join(FILE)).unwrap(), git(&tree, &["--no-optional-locks", "status", "--porcelain", "-uall"]))
    };
    let before = (held("t1"), held("t2"));
    assert!(repository.ran("t2").is_some());
    assert_eq!((held("t1"), held("t2")), before);
}

// spec: clash-notice/notice/the-notice-says-which-task-which-files-and-where-to-read-its-changes
#[test]
fn the_notice_says_which_task_which_files_and_where_to_read_them() {
    let repository = clashing();
    repository.set("t1", "src/invoices.rs", &[(1, "one")]);
    repository.set("t2", "src/invoices.rs", &[(1, "two")]);
    let tree = repository.tree("t1");
    let notice = repository.ran("t2");
    assert!(names(&notice, &["\"Refund limits\"", "branch t1", tree.to_str().unwrap(), FILE, "src/invoices.rs", "would conflict", "only to read", "go on"]), "{notice:?}");
}

#[test]
fn the_tree_of_a_released_worktree_is_its_branch() {
    let repository = clashing();
    let head = commit(&repository.tree("t1"), "Change");
    let found = Snapshot::of(&Tree::Released { repository: repository.root.clone(), branch: "t1".into() }).unwrap();
    assert_eq!((found.head.as_str(), found.files.contains_key(FILE)), (head.as_str(), true));
}

/// Removes the idle worktree of "t1" and keeps its branch, as Alondra does.
fn release(repository: &mut Repository) {
    let tree = repository.tree("t1");
    let folder = tree.parent().unwrap();
    let record = serde_json::json!({"repository": repository.root, "root": {"path": folder.parent().unwrap(), "volume_id": "test"}});
    std::fs::write(folder.join(".alondra-repository.json"), record.to_string()).unwrap();
    git(&repository.root, &["worktree", "remove", "--force", tree.to_str().unwrap()]);
    repository.state.tasks.get_mut(&"t1".into()).unwrap().worktrees.values_mut().for_each(|worktree| worktree.end = Some(WorktreeEnd::ReleasedWhileIdle));
}

// spec: clash-notice/notice/a-task-whose-worktree-was-released-is-read-from-its-branch
#[test]
fn a_released_worktree_is_read_from_its_branch() {
    let mut repository = clashing();
    let tree = repository.tree("t1");
    let head = commit(&tree, "Change");
    release(&mut repository);
    let notice = repository.ran("t2");
    assert!(names(&notice, &["Refund limits", "branch t1", &head[..12]]) && !names(&notice, &[tree.to_str().unwrap()]), "{notice:?}");
}

// spec: clash-notice/notice/what-does-not-fit-is-counted
#[test]
fn what_does_not_fit_is_counted() {
    let mut repository = Repository::new();
    repository.add("t2", "Refund dates");
    let files: Vec<String> = (0..60).map(|n| format!("src/a_rather_long_folder_name/file_number_{n:02}.rs")).collect();
    for id in ["t2", "a1", "a2", "a3", "a4", "a5"] {
        if id != "t2" {
            repository.add(id, &format!("Task {id} {}", "with a long title ".repeat(10)));
        }
        for file in &files {
            write(&repository.tree(id), file, &format!("{id}\n"));
        }
    }
    let notice = repository.ran("t2").unwrap();
    assert!(notice.len() <= 2048, "{}", notice.len());
    let sections: Vec<&str> = notice.split("\n\"").skip(1).collect();
    assert_eq!(sections.len(), 5, "{notice}");
    for (n, section) in sections.iter().enumerate() {
        assert!(section.starts_with(&format!("Task a{}", n + 1)));
        let listed = section.lines().filter(|line| line.starts_with("- src/")).inspect(|line| assert!(line.ends_with(".rs"), "{line}")).count();
        let left: usize = section.lines().find_map(|line| line.strip_prefix("- … and ")?.split(' ').next()?.parse().ok()).unwrap();
        assert_eq!(listed + left, 60, "{section}");
    }
}

fn told() -> Repository {
    let repository = clashing();
    assert!(names(&repository.ran("t2"), &["Refund limits", FILE]));
    repository
}

// spec: clash-notice/once/what-was-told-is-not-told-again
#[test]
fn what_was_told_is_not_told_again() {
    let mut repository = told();
    assert_eq!(repository.ran("t2"), None);
    repository.set("t1", FILE, &[(50, "one"), (80, "one")]);
    repository.set("t2", FILE, &[(50, "two"), (80, "two")]);
    repository.ran("t1");
    assert_eq!(repository.ran("t2"), None);
    repository.set("t1", FILE, &[]);
    repository.ran("t1");
    assert_eq!(repository.ran("t2"), None);
    repository.set("t1", FILE, &[(50, "one")]);
    repository.ran("t1");
    assert_eq!(repository.ran("t2"), None);
    repository.clashes = Clashes::default();
    assert_eq!(repository.ran("t2"), None);
    assert_eq!(repository.ask("t2", NoticeEvent::Started, None, "t2"), Answer::default());
    assert_eq!(repository.ran("t2"), None);
}

// spec: clash-notice/once/another-file-gives-a-notice-with-that-file-alone
#[test]
fn another_file_gives_a_notice_with_that_file_alone() {
    let repository = told();
    repository.set("t1", "src/invoices.rs", &[(10, "one")]);
    repository.ran("t1");
    repository.set("t2", "src/invoices.rs", &[(10, "two")]);
    let notice = repository.ran("t2");
    assert!(names(&notice, &["Refund limits", "src/invoices.rs"]) && !names(&notice, &[FILE]), "{notice:?}");
}

// spec: clash-notice/once/another-task-gives-its-own-notice
#[test]
fn another_task_gives_its_own_notice() {
    let mut repository = told();
    repository.add("t3", "Refund reasons");
    repository.set("t3", FILE, &[(50, "three")]);
    repository.ran("t3");
    let notice = repository.ran("t2");
    assert!(names(&notice, &["Refund reasons"]) && !names(&notice, &["Refund limits"]), "{notice:?}");
}

// spec: clash-notice/once/a-compacted-conversation-is-told-once-more-of-what-still-clashes
#[test]
fn a_compacted_conversation_is_told_once_more() {
    let repository = told();
    repository.log.forget("t2", "").unwrap();
    assert_eq!(repository.ask("t2", NoticeEvent::Compacted, None, "t2"), Answer::default());
    assert!(names(&repository.ran("t2"), &["Refund limits", FILE]));
    assert_eq!(repository.ran("t2"), None);
}

// spec: clash-notice/once/the-agent-of-the-next-stage-is-told
// spec: clash-notice/once/a-subagent-is-told-apart
#[test]
fn another_session_and_a_subagent_are_told_apart() {
    let repository = told();
    let next = repository.ask("t2", NoticeEvent::Ran, None, "next-stage");
    assert!(names(&next.notice, &["Refund limits", FILE]), "{next:?}");
    let subagent = repository.ask("t2", NoticeEvent::Ran, Some("a"), "t2");
    assert!(names(&subagent.notice, &["Refund limits", FILE]), "{subagent:?}");
    assert_eq!(repository.ask("t2", NoticeEvent::Ran, Some("a"), "t2").notice, None);
}

fn pull_request(repository: &mut Repository, task: &str, state: alondra_domain_model::PrState) {
    let pr = alondra_domain_model::PullRequest::registered("pr".into(), task.into(), "github.com".into(), "ana/refunds".into(), 1, "head".into(), "main".into(), state, None, Vec::new());
    repository.state.tasks.get_mut(&task.into()).unwrap().pr_id = Some(pr.id.clone());
    repository.state.pull_requests.insert(pr.id.clone(), pr);
}

/// "t1" as a task whose node the user paused, built with the commands that pause one.
fn pause(repository: &mut Repository) {
    let mut state = DomainState::new("epoch");
    let (user, orchestrator) = (Actor::User { user_id: "u".into() }, Actor::Orchestrator { generation: 0 });
    let commands = [
        (Actor::System, Command::RegisterAgent { agent_id: "a".into(), name: "a".into(), at: 0 }),
        (user, Command::CreateRequest { request_id: "r".into(), body: "Work".into(), auto_merge: false, maintenance: false, message: false }),
        (orchestrator.clone(), Command::TitleRequest { request_id: "r".into(), title: "Work".into() }),
        (orchestrator, Command::CreateTask {
            priority: Default::default(), task_id: "t1".into(), request_id: "r".into(), title: "Refund limits".into(), agent_id: None,
            review_prs: false, dependencies: Default::default(), stack: None, launch: Some(LaunchPlan::new("node", "/tmp")),
            plan_items: None, continues: None,
        }),
        (Actor::System, Command::AdmitExecution {
            provider: Default::default(), task_id: "t1".into(), agent_id: "a".into(), conversation: "c".into(), instance: "i".into(),
            host: "h".into(), model: None, account: None, leaves_limit: None,
        }),
    ];
    let mut run = |actor: Actor, command: Command| {
        let envelope = CommandEnvelope {
            protocol_version: PROTOCOL_VERSION, data_epoch: state.data_epoch.clone(),
            command_id: format!("c-{}", state.revision).into(), expected_revision: state.revision, command,
        };
        state.execute(&actor, &envelope).unwrap();
    };
    commands.into_iter().for_each(|(actor, command)| run(actor, command));
    let pause = Pause { reason: PauseReason::ByUser, since: 1, cut: None, turn_since: None, cleanup: PauseCleanup::Done, released: false };
    run(Actor::System, Command::MoveNode { agent_id: "a".into(), event: NodeEvent::Paused { pause } });
    assert!(state.node_pause(&"a".into()).is_some(), "the fixture is a paused task");
    state.tasks.get_mut(&"t1".into()).unwrap().worktrees = repository.state.tasks[&"t1".into()].worktrees.clone();
    state.tasks.insert("t2".into(), repository.state.tasks[&"t2".into()].clone());
    repository.state = state;
}

// spec: clash-notice/tasks/a-task-counts-until-its-work-is-merged
#[test]
fn a_task_counts_until_its_work_is_merged() {
    use alondra_domain_model::{PrState, TaskState};
    for state in [TaskState::Running, TaskState::NeedsYou, TaskState::ForYourReview, TaskState::WaitingDependency] {
        let mut repository = clashing();
        repository.state.tasks.get_mut(&"t1".into()).unwrap().state = state;
        if state == TaskState::ForYourReview {
            pull_request(&mut repository, "t1", PrState::Open);
        }
        assert!(names(&repository.ran("t2"), &["Refund limits", FILE]), "{state:?}");
    }
    let mut paused = clashing();
    pause(&mut paused);
    assert!(names(&paused.ran("t2"), &["Refund limits", FILE]), "paused");
    let mut delivered = clashing();
    commit(&delivered.tree("t1"), "Change");
    delivered.state.tasks.get_mut(&"t1".into()).unwrap().state = TaskState::ForYourReview;
    pull_request(&mut delivered, "t1", PrState::Open);
    release(&mut delivered);
    assert!(names(&delivered.ran("t2"), &["Refund limits", "branch t1"]), "delivered and released");
}

// spec: clash-notice/tasks/a-task-whose-work-ended-does-not-count
#[test]
fn a_task_whose_work_ended_does_not_count() {
    use alondra_domain_model::{PrState, TaskState};
    let mut merged = clashing();
    pull_request(&mut merged, "t1", PrState::Merged);
    assert_eq!(merged.ran("t2"), None);
    let mut cancelled = clashing();
    cancelled.state.tasks.get_mut(&"t1".into()).unwrap().state = TaskState::Cancelled;
    assert_eq!(cancelled.ran("t2"), None);
}

// spec: clash-notice/tasks/work-that-builds-on-the-other-is-not-compared-with-it
#[test]
fn stacked_work_is_not_compared_with_what_it_builds_on() {
    let mut repository = clashing();
    repository.state.tasks.get_mut(&"t2".into()).unwrap().stack = Some(alondra_domain_model::StackDependency {
        upstream_task: "t1".into(), presentation_id: "p".into(), pr_id: "pr".into(), head: "head".into(),
    });
    assert_eq!(repository.ran("t2"), None);
    assert_eq!(repository.ran("t1"), None);
}

// spec: clash-notice/tasks/the-worktrees-of-one-task-are-not-compared-with-each-other
#[test]
fn the_worktrees_of_one_task_are_not_compared_with_each_other() {
    let mut repository = Repository::new();
    repository.add("t1", "Refund limits");
    repository.add("sub", "Subagent");
    let tree = repository.tree("sub");
    repository.state.tasks.remove(&"sub".into());
    repository.holds("t1", &tree);
    repository.set("t1", FILE, &[(50, "one")]);
    repository.set("sub", FILE, &[(50, "two")]);
    let asked = Asked { event: NoticeEvent::Ran, agent: Some("a".into()), cwd: tree, later: false };
    let session = Session { session: "t1".into(), task: "t1".into() };
    assert_eq!(repository.clashes.notice(Arc::new(repository.state.clone()), &session, asked, repository.log.clone()), Answer::default());
}

// spec: clash-notice/tasks/the-same-path-in-another-repository-is-no-clash
#[test]
fn the_same_path_in_another_repository_is_no_clash() {
    let mut repository = clashing();
    let other = Repository::two();
    let tree = other.tree("t1");
    write(&tree, FILE, &lines(&[(50, "three")]));
    repository.state.tasks.insert("t3".into(), task("t3", "Elsewhere"));
    repository.holds("t3", &tree);
    repository.state.tasks.get_mut(&"t1".into()).unwrap().worktrees.clear();
    assert_eq!(repository.ran("t2"), None);
}

// spec: clash-notice/tasks/each-of-the-two-agents-is-told-once-and-nothing-else-happens
#[test]
fn each_of_the_two_agents_is_told_once() {
    let repository = clashing();
    let count = |id: &str| (0..3).filter_map(|_| repository.ran(id)).count();
    assert!(names(&repository.ran("t2"), &["Refund limits"]));
    assert_eq!(count("t2"), 0);
    assert_eq!(count("t1"), 1);
}

// spec: clash-notice/tasks/an-agent-at-rest-is-not-woken
#[test]
fn an_agent_at_rest_hears_of_it_with_its_next_command() {
    let repository = Repository::two();
    repository.set("t1", FILE, &[(50, "one")]);
    assert_eq!(repository.ran("t1"), None);
    repository.set("t2", FILE, &[(50, "two")]);
    assert!(repository.ran("t2").is_some());
    assert!(repository.log.clashes_known("t1", "").unwrap().is_empty());
    assert!(names(&repository.ran("t1"), &["Refund dates", FILE]));
}

// spec: clash-notice/tasks/two-changes-at-the-same-time-are-seen-by-one-side-at-least
#[test]
fn two_changes_at_the_same_time_are_seen_by_one_side_at_least() {
    for _ in 0..5 {
        let repository = Repository::two();
        repository.ran("t1");
        repository.ran("t2");
        repository.set("t1", FILE, &[(80, "one")]);
        repository.set("t2", FILE, &[(80, "two")]);
        let together: Vec<bool> = std::thread::scope(|scope| {
            let asks = ["t1", "t2"].map(|id| scope.spawn(|| repository.ran(id).is_some()));
            asks.map(|ask| ask.join().unwrap()).to_vec()
        });
        assert!(together.contains(&true));
        repository.ran("t1");
        repository.ran("t2");
        assert_eq!(locked(&repository.log.told).len(), 2);
    }
}

#[test]
fn a_change_told_later_is_looked_at_when_collected() {
    let repository = clashing();
    let ask = |event, later| {
        let asked = Asked { event, agent: None, cwd: repository.tree("t2"), later };
        repository.clashes.notice(Arc::new(repository.state.clone()), &Session { session: "t2".into(), task: "t2".into() }, asked, repository.log.clone())
    };
    assert_eq!(ask(NoticeEvent::Collect, false), Answer::default());
    assert_eq!(ask(NoticeEvent::Ran, true), Answer::default());
    assert!(names(&ask(NoticeEvent::Collect, false).notice, &["Refund limits", FILE]));
    assert_eq!(ask(NoticeEvent::Collect, false), Answer::default());
}
