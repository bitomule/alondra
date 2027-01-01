use super::*;
use crate::probata_reading::tests::{commit, git, write};
use crate::test_support::Directory;
use anyhow::Result;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

const SETTINGS: &str = "format = 2\n\n[specs]\nenabled = true\nengine = 'probata'\n";
const METHODS: &str = "[runner.unit]\npath = \"tools/runner.sh\"\ninputs = [\"state/\", \"src/\"]\n";
const DECISION: &str = "+++\ntitle = \"Refund what is left\"\ncomponent = \"refunds\"\n+++\n\n## Context\n\nA refund has a limit.\n\n## Decision\n\nWhat is left is the limit.\n\n## Consequences\n\nNone.\n\n## Confirmation\n\nThe rules.\n";
const CODE: &str = concat!("// ", "implements: refunds\nfn refund() {}\n");
const INVOICES: &str = concat!("// ", "implements: invoices\nfn invoice() {}\n");

/// What the daemon keeps, in memory.
#[derive(Default)]
struct Log {
    told: Mutex<Vec<(String, String, String, bool)>>,
    checkouts: Mutex<HashMap<(String, String), String>>,
}

impl Log {
    fn records(&self) -> Vec<(String, String)> {
        locked(&self.told).iter().map(|(_, agent, component, _)| (agent.clone(), component.clone())).collect()
    }
}

impl NoticeLog for Log {
    fn known(&self, session: &str, agent: &str) -> Result<Vec<String>> {
        Ok(locked(&self.told).iter().filter(|(s, a, _, forgotten)| s == session && a == agent && !forgotten).map(|told| told.2.clone()).collect())
    }
    fn claim(&self, session: &Session, agent: &str, components: &[String]) -> Result<Vec<String>> {
        let mut told = locked(&self.told);
        let mut claimed = Vec::new();
        for component in components {
            if !told.iter().any(|(s, a, c, forgotten)| *s == session.session && a == agent && c == component && !forgotten) {
                told.push((session.session.clone(), agent.to_owned(), component.clone(), false));
                claimed.push(component.clone());
            }
        }
        Ok(claimed)
    }
    fn clashes_known(&self, _: &str, _: &str) -> Result<Vec<alondra_engine_ports::clashes::Clashed>> {
        Ok(Vec::new())
    }
    fn claim_clashes(&self, _: &Session, _: &str, _: &[alondra_engine_ports::clashes::Clashed]) -> Result<Vec<alondra_engine_ports::clashes::Clashed>> {
        Ok(Vec::new())
    }
    fn forget(&self, session: &str, agent: &str) -> Result<()> {
        locked(&self.told).iter_mut().filter(|(s, a, _, _)| s == session && a == agent).for_each(|told| told.3 = true);
        Ok(())
    }
    fn checkout(&self, session: &str, root: &str) -> Result<Option<String>> {
        Ok(locked(&self.checkouts).get(&(session.to_owned(), root.to_owned())).cloned())
    }
    fn save_checkout(&self, session: &str, root: &str, state: &str) -> Result<()> {
        locked(&self.checkouts).insert((session.to_owned(), root.to_owned()), state.to_owned());
        Ok(())
    }
}

fn feature(component: &str, scenarios: &[(&str, &str, &str)]) -> String {
    let mut text = format!("@spec:{component}.rules\nFeature: {component}\n  What {component} do.\n");
    for (id, tags, title) in scenarios {
        let criteria = if tags.contains("@agent") { "    Criteria: it holds\n" } else { "" };
        text.push_str(&format!("\n  @id:{id} {tags}\n  Scenario: {title}\n{criteria}    Given an order\n    When it is read\n    Then it holds\n"));
    }
    text
}

const REFUND_RULES: [(&str, &str, &str); 3] = [
    ("limit", "@unit @decision:refund-what-is-left", "A refund never exceeds what is left"),
    ("twice", "@unit", "A second refund takes the rest"),
    ("reason", "@agent", "A refund says its reason"),
];

/// A project whose specs Probata reads, committed and pushed to its remote base.
struct Project {
    dir: Directory,
    root: PathBuf,
    notices: Notices,
    log: Arc<Log>,
    reads: Arc<AtomicUsize>,
    session: Session,
}

impl Project {
    fn new() -> Self {
        Self::with(&[("specs/refunds/refunds.feature", &feature("refunds", &REFUND_RULES)), ("specs/refunds/adr/refund-what-is-left.md", DECISION)])
    }

    fn with(files: &[(&str, &str)]) -> Self {
        let dir = Directory::new();
        let root = dir.join("repo");
        std::fs::create_dir_all(&root).unwrap();
        git(&root, &["init", "-q", "-b", "main"]);
        let invoices = feature("invoices", &[("total", "@unit", "An invoice adds its lines"), ("paid", "@unit", "A paid invoice stays paid")]);
        for (path, text) in [
            ("alondra.toml", SETTINGS), ("specs/probata.toml", METHODS), ("specs/invoices/invoices.feature", &invoices), ("tools/runner.sh", "#!/bin/sh\n"),
            ("state/rates.txt", "1.0\n"), ("README.md", "Refunds\n"), ("src/refunds.rs", CODE), ("src/refund_limits.rs", CODE), ("src/invoices.rs", INVOICES),
        ] {
            write(&root, path, text);
        }
        for (path, text) in files {
            write(&root, path, text);
        }
        let head = commit(&root, "Refunds");
        git(&root, &["update-ref", "refs/remotes/origin/main", &head]);
        git(&root, &["checkout", "-q", "-b", "work"]);
        let root = root.canonicalize().unwrap();
        let reads = Arc::new(AtomicUsize::new(0));
        let counted = reads.clone();
        let notices = Notices::waiting(Duration::from_secs(120), Some(Box::new(move || { counted.fetch_add(1, Ordering::SeqCst); })));
        Self { dir, root, notices, log: Arc::default(), reads, session: Session { session: "session-1".into(), task: "t-1".into() } }
    }

    fn ask(&self, event: NoticeEvent, agent: Option<&str>) -> Answer {
        self.notices.notice(&self.session, Asked { event, agent: agent.map(str::to_owned), cwd: self.root.clone(), later: false }, self.log.clone())
    }

    fn started(&self) {
        assert_eq!(self.ask(NoticeEvent::Started, None), Answer::default());
    }

    fn edit_by(&self, file: &str, agent: Option<&str>) -> Option<String> {
        let path = self.root.join(file);
        let mut text = std::fs::read_to_string(&path).unwrap_or_default();
        text.push_str("// changed\n");
        write(&self.root, file, &text);
        let answer = self.ask(NoticeEvent::Edited { files: vec![path] }, agent);
        assert_eq!(answer.problem, None);
        answer.notice
    }

    fn edit(&self, file: &str) -> Option<String> {
        self.edit_by(file, None)
    }

    /// The notice after a shell command that did `command`.
    fn ran(&self, command: impl FnOnce(&Path)) -> Option<String> {
        command(&self.root);
        let answer = self.ask(NoticeEvent::Ran, None);
        assert_eq!(answer.problem, None);
        answer.notice
    }

    fn append(root: &Path, file: &str) {
        let text = std::fs::read_to_string(root.join(file)).unwrap_or_default();
        write(root, file, &format!("{text}// by a command\n"));
    }
}

fn about(notice: &Option<String>, component: &str) -> bool {
    notice.as_deref().is_some_and(|text| text.contains(&format!("\"{component}\"")))
}

// spec: edit-notice/changes/shell-command
// spec: edit-notice/changes/failed-command
#[test]
fn a_file_a_shell_command_writes_counts_whatever_it_exits_with() {
    let project = Project::new();
    project.started();
    assert!(about(&project.ran(|root| Project::append(root, "src/refunds.rs")), "refunds"));
}

// spec: edit-notice/changes/edit-that-fails
#[test]
fn an_edit_that_leaves_the_file_as_it_was_says_nothing() {
    let project = Project::new();
    project.started();
    let failed = project.ask(NoticeEvent::Edited { files: vec![project.root.join("src/refunds.rs")] }, None);
    assert_eq!(failed, Answer::default());
    assert!(about(&project.edit("src/refunds.rs"), "refunds"));
}
// spec: edit-notice/changes/committed-by-command
#[test]
fn a_command_that_changes_a_file_and_commits_it_counts() {
    let project = Project::new();
    project.started();
    let notice = project.ran(|root| {
        Project::append(root, "src/refunds.rs");
        commit(root, "Change refunds");
    });
    assert!(about(&notice, "refunds"), "{notice:?}");
}

// spec: edit-notice/changes/brought-by-git
#[test]
fn what_a_rebase_brings_does_not_count() {
    let project = Project::new();
    Project::append(&project.root, "README.md");
    commit(&project.root, "Readme");
    git(&project.root, &["checkout", "-q", "-b", "base", "main"]);
    Project::append(&project.root, "src/refunds.rs");
    let newer = commit(&project.root, "Newer base");
    git(&project.root, &["update-ref", "refs/remotes/origin/main", &newer]);
    git(&project.root, &["checkout", "-q", "work"]);
    project.started();
    assert_eq!(project.ran(|root| { git(root, &["rebase", "-q", "origin/main"]); }), None);
    assert!(about(&project.ran(|root| Project::append(root, "src/refunds.rs")), "refunds"));
}

// spec: edit-notice/changes/already-changed
#[test]
fn what_was_changed_before_the_session_does_not_count() {
    let project = Project::new();
    Project::append(&project.root, "src/refunds.rs");
    project.started();
    let notice = project.ran(|root| Project::append(root, "src/invoices.rs"));
    assert!(about(&notice, "invoices") && !about(&notice, "refunds"), "{notice:?}");
}

// spec: edit-notice/changes/reading
#[test]
fn a_command_that_only_reads_says_nothing() {
    let project = Project::new();
    project.started();
    assert_eq!(project.ran(|root| { std::fs::read(root.join("src/refunds.rs")).unwrap(); }), None);
}

// spec: edit-notice/changes/new-file
#[test]
fn a_new_file_counts_by_what_it_says_it_implements() {
    let project = Project::new();
    project.started();
    write(&project.root, "src/refund_notes.rs", CODE);
    assert!(about(&project.edit("src/refund_notes.rs"), "refunds"));
}

// spec: edit-notice/changes/nothing-to-say
#[test]
fn where_probata_has_nothing_to_say_neither_does_alondra() {
    let project = Project::new();
    assert_eq!(project.edit("README.md"), None);
    for settings in [None, Some("format = 2\n\n[specs]\nenabled = false\n"), Some("format = 2\n\n[specs]\nenabled = true\n")] {
        let project = Project::new();
        match settings {
            None => std::fs::remove_file(project.root.join("alondra.toml")).unwrap(),
            Some(text) => write(&project.root, "alondra.toml", text),
        }
        assert_eq!(project.edit("src/refunds.rs"), None, "{settings:?}");
    }
    let outside = project.dir.join("loose/notes.rs");
    write(&project.dir, "loose/notes.rs", CODE);
    assert_eq!(project.ask(NoticeEvent::Edited { files: vec![outside] }, None), Answer::default());
}

// spec: edit-notice/changes/other-checkout
#[test]
fn a_file_of_another_checkout_follows_that_checkouts_specs() {
    let project = Project::new();
    let other = project.dir.join("tree");
    git(&project.root, &["worktree", "add", "-q", "-b", "other", other.to_str().unwrap()]);
    let mut rules = REFUND_RULES.to_vec();
    rules.push(("fourth", "@unit", "A refund is dated"));
    write(&other, "specs/refunds/refunds.feature", &feature("refunds", &rules));
    let other = other.canonicalize().unwrap();
    let answer = project.ask(NoticeEvent::Edited { files: vec![other.join("src/refunds.rs")] }, Some("a"));
    assert!(answer.notice.as_deref().is_some_and(|text| text.contains("4 rules")), "{answer:?}");
}

// spec: edit-notice/content/small-part
#[test]
fn a_part_that_fits_is_listed_whole() {
    let project = Project::new();
    let tests = [concat!("// ", "spec: refunds/rules/limit\n"), concat!("// ", "spec: refunds/rules/twice\n")].concat();
    write(&project.root, "tests/refunds_test.rs", &tests);
    let notice = project.edit("src/refunds.rs").unwrap();
    for held in ["src/refunds.rs", "\"refunds\": 3 rules", "A refund never exceeds what is left", "A second refund takes the rest", "A refund says its reason", "Refund what is left", "re-opens 2 checks: 1 unit, 1 agent", "spec_rules with the file or a rule"] {
        assert!(notice.contains(held), "{held} is missing from {notice}");
    }
}

fn numbered(rules: usize) -> Vec<(String, String, String)> {
    (1..=rules).map(|n| (format!("r{n:03}"), format!("@unit @decision:d{:02}", n % 31), format!("Rule number {n:03} holds"))).collect()
}

fn feature_of(component: &str, rules: &[(String, String, String)]) -> String {
    let rules: Vec<(&str, &str, &str)> = rules.iter().map(|(id, tags, title)| (id.as_str(), tags.as_str(), title.as_str())).collect();
    feature(component, &rules)
}

// spec: edit-notice/content/file-rules-first
#[test]
fn the_rules_the_file_names_go_first() {
    let rules: Vec<_> = numbered(10).into_iter().map(|(id, _, title)| (id, "@unit".to_owned(), title)).collect();
    let project = Project::with(&[("specs/refunds/refunds.feature", &feature_of("refunds", &rules))]);
    let marks = concat!("// ", "spec: refunds/rules/r007\n// ", "spec: refunds/rules/r009\n");
    write(&project.root, "src/refunds.rs", &format!("{CODE}{marks}"));
    let notice = project.edit("src/refunds.rs").unwrap();
    let listed: Vec<&str> = notice.lines().filter(|line| line.contains("Rule number")).collect();
    let numbers: Vec<String> = [7, 9, 1, 2, 3, 4, 5, 6, 8, 10].iter().map(|n| format!("Rule number {n:03}")).collect();
    assert_eq!(listed.len(), 10, "{notice}");
    for (line, number) in listed.iter().zip(&numbers) {
        assert!(line.contains(number.as_str()), "{notice}");
    }
    assert!(listed[0].ends_with("(named by the file)") && listed[1].ends_with("(named by the file)") && !listed[2].contains("named by"), "{notice}");
}

fn left_out(notice: &str, noun: &str) -> usize {
    notice.lines().find(|line| line.starts_with("- … and") && line.contains(noun))
        .and_then(|line| line.split_whitespace().nth(3)).and_then(|n| n.parse().ok()).unwrap_or(0)
}

// spec: edit-notice/content/large-part
#[test]
fn a_part_that_does_not_fit_says_how_many_are_left_out() {
    let rules = numbered(537);
    let decisions: Vec<(String, String)> = (0..31).map(|n| {
        let title = format!("Decision {n:02} {}", "about how much is left to refund ".repeat(34));
        (format!("specs/refunds/adr/d{n:02}.md"), DECISION.replace("Refund what is left", title.trim()))
    }).collect();
    let feature = feature_of("refunds", &rules);
    let mut files: Vec<(&str, &str)> = decisions.iter().map(|(path, text)| (path.as_str(), text.as_str())).collect();
    files.push(("specs/refunds/refunds.feature", &feature));
    let project = Project::with(&files);
    write(&project.root, "src/refunds.rs", &format!("{CODE}{}{}", concat!("// ", "spec: refunds/rules/r500\n"), concat!("// ", "spec: refunds/rules/r501\n")));
    let notice = project.edit("src/refunds.rs").unwrap();
    assert!(notice.len() <= 4096, "{}", notice.len());
    assert!(notice.contains("Rule number 500") && notice.contains("Rule number 501") && notice.contains("re-opens") && notice.contains("spec_rules"), "{notice}");
    let listed: Vec<&str> = notice.lines().filter(|line| line.contains("Rule number")).collect();
    assert!(listed.iter().all(|line| line.contains(" holds")), "every title is whole: {notice}");
    assert_eq!(listed.len() + left_out(&notice, "rule"), 537, "{notice}");
    let decided: Vec<&str> = notice.lines().filter(|line| line.starts_with("- Decision")).collect();
    assert!(decided.iter().all(|line| line.ends_with("refund")), "{notice}");
    assert_eq!(decided.len() + left_out(&notice, "decision"), 31, "{notice}");
    let rests = notice.split_once("\nRests on:").map_or("", |(_, rest)| rest.split_once("\nA change").unwrap().0);
    assert!(rests.len() + "\nRests on:".len() <= 1024, "{}", rests.len());
}

// spec: edit-notice/content/several-parts
#[test]
fn a_file_of_several_parts_gets_one_notice() {
    let project = Project::new();
    let marks = [concat!("// ", "spec: refunds/rules/twice\n"), concat!("// ", "spec: invoices/rules/total\n"), concat!("// ", "spec: invoices/rules/paid\n")].concat();
    write(&project.root, "src/both.rs", &marks);
    let notice = project.edit("src/both.rs").unwrap();
    assert!(notice.len() <= 4096 && notice.contains("\"refunds\"") && notice.contains("\"invoices\""), "{notice}");
    let listed: Vec<&str> = notice.lines().filter(|line| line.starts_with("- refunds: ") || line.starts_with("- invoices: ")).collect();
    assert!(listed.len() > 3 && listed[..3].iter().all(|line| line.ends_with("(named by the file)")), "{notice}");
}

// spec: edit-notice/content/very-long-title
#[test]
fn a_title_too_long_to_fit_is_counted_not_cut() {
    let title = "long ".repeat(1000);
    let project = Project::with(&[("specs/refunds/refunds.feature", &feature("refunds", &[("long", "@unit", title.trim())]))]);
    write(&project.root, "src/refunds.rs", &format!("{CODE}{}", concat!("// ", "spec: refunds/rules/long\n")));
    let notice = project.edit("src/refunds.rs").unwrap();
    assert!(notice.len() <= 4096 && !notice.contains("long long"), "{notice}");
    assert_eq!(left_out(&notice, "rule"), 1, "{notice}");
}

// spec: edit-notice/once/same-part-once
#[test]
fn a_second_change_of_the_same_part_says_nothing() {
    let project = Project::new();
    assert!(about(&project.edit("src/refunds.rs"), "refunds"));
    assert_eq!(project.edit("src/refunds.rs"), None);
    assert_eq!(project.edit("src/refund_limits.rs"), None);
}

// spec: edit-notice/once/another-part
#[test]
fn another_part_has_its_own_notice() {
    let project = Project::new();
    project.edit("src/refunds.rs").unwrap();
    write(&project.root, "src/both.rs", &[concat!("// ", "spec: refunds/rules/twice\n"), concat!("// ", "spec: invoices/rules/total\n")].concat());
    let notice = project.edit("src/both.rs");
    assert!(about(&notice, "invoices") && !about(&notice, "refunds"), "{notice:?}");
}

// spec: edit-notice/once/two-at-once
#[test]
fn two_changes_at_the_same_time_give_one_notice() {
    let project = Project::new();
    let notices: Vec<Answer> = std::thread::scope(|scope| {
        ["src/refunds.rs", "src/refund_limits.rs"].map(|file| {
            let project = &project;
            scope.spawn(move || project.ask(NoticeEvent::Edited { files: vec![project.root.join(file)] }, None))
        }).into_iter().map(|thread| thread.join().unwrap()).collect()
    });
    assert_eq!(notices.iter().filter(|answer| answer.notice.is_some()).count(), 1, "{notices:?}");
}

// spec: edit-notice/once/each-subagent
#[test]
fn each_subagent_gets_its_own_notice() {
    let project = Project::new();
    project.edit("src/refunds.rs").unwrap();
    assert!(project.edit_by("src/refunds.rs", Some("a")).is_some());
    assert!(project.edit_by("src/refunds.rs", Some("b")).is_some());
    assert_eq!(project.edit_by("src/refunds.rs", Some("a")), None);
    assert_eq!(project.log.records().iter().filter(|(agent, _)| agent.is_empty()).count(), 1);
}

// spec: edit-notice/once/after-compaction
#[test]
fn a_compacted_conversation_gets_the_notice_again() {
    let project = Project::new();
    project.edit("src/refunds.rs").unwrap();
    project.ask(NoticeEvent::Compacted, None);
    assert!(about(&project.edit("src/refunds.rs"), "refunds"));
    assert_eq!(project.edit("src/refunds.rs"), None);
    assert_eq!(project.log.records().len(), 2, "both notices stay recorded");
}

// spec: edit-notice/once/after-resume
#[test]
fn a_resumed_session_and_a_restarted_daemon_repeat_nothing() {
    let mut project = Project::new();
    project.edit("src/refunds.rs").unwrap();
    project.started();
    assert_eq!(project.edit("src/refunds.rs"), None, "paused and resumed, or resumed by a new host");
    project.notices = Notices::default();
    assert_eq!(project.edit("src/refunds.rs"), None, "the daemon restarted");
}

// spec: edit-notice/once/next-stage
#[test]
fn the_agent_of_the_next_stage_gets_its_own() {
    let mut project = Project::new();
    project.edit("src/refunds.rs").unwrap();
    project.session.session = "session-2".into();
    assert!(about(&project.edit("src/refunds.rs"), "refunds"));
}

/// Notices whose reading of the specs waits until `open` is set.
fn gated(project: &mut Project, limit: Duration) -> Arc<AtomicBool> {
    let open = Arc::new(AtomicBool::new(false));
    let gate = open.clone();
    let counted = project.reads.clone();
    project.notices = Notices::waiting(limit, Some(Box::new(move || {
        counted.fetch_add(1, Ordering::SeqCst);
        while !gate.load(Ordering::SeqCst) {
            std::thread::park_timeout(Duration::from_millis(5));
        }
    })));
    open
}

/// The reading that was left running has ended once its turn of the checkout is free.
fn read_ended(project: &Project) {
    let turn = locked(&project.notices.0.reading).get(&project.root).unwrap().clone();
    drop(locked(&turn));
}

// spec: edit-notice/never-holds/slow
// spec: edit-notice/never-holds/slow-comes-later
// spec: edit-notice/record/only-given
#[test]
fn a_slow_notice_is_left_for_the_next_change_of_the_part() {
    assert_eq!(Notices::default().0.limit, Duration::from_secs(3));
    let mut project = Project::new();
    let open = gated(&mut project, Duration::from_secs(10));
    write(&project.root, "src/refunds.rs", &format!("{CODE}// once\n"));
    let answer = project.ask(NoticeEvent::Edited { files: vec![project.root.join("src/refunds.rs")] }, None);
    assert_eq!(answer.notice, None);
    let problem = answer.problem.unwrap();
    assert!(problem.contains("session-1") && problem.contains("src/refunds.rs") && problem.contains("timed out") && !problem.contains('\n'), "{problem}");
    assert_eq!(project.log.records(), [], "a notice that did not arrive is not recorded");
    open.store(true, Ordering::SeqCst);
    read_ended(&project);
    assert!(about(&project.edit("src/refund_limits.rs"), "refunds"));
    assert_eq!(project.edit("src/refunds.rs"), None);
}

// spec: edit-notice/never-holds/fails
// spec: edit-notice/never-holds/tries-again
#[test]
fn a_notice_that_cannot_be_made_is_logged_and_tried_again() {
    let project = Project::new();
    let good = feature("refunds", &REFUND_RULES);
    write(&project.root, "specs/refunds/refunds.feature", "@spec:refunds.rules\nFeature: Refunds\nScenari: broken\n");
    let ask = |project: &Project| project.ask(NoticeEvent::Edited { files: vec![project.root.join("src/refunds.rs")] }, None);
    let answer = ask(&project);
    assert_eq!(answer.notice, None);
    assert!(answer.problem.as_deref().is_some_and(|line| line.contains("session-1") && line.contains("src/refunds.rs") && !line.contains('\n')), "{answer:?}");
    write(&project.root, "specs/refunds/refunds.feature", &good);
    assert!(about(&ask(&project).notice, "refunds"), "the specs were fixed");
    std::fs::write(project.root.join(".git/index"), "not an index").unwrap();
    let answer = project.ask(NoticeEvent::Ran, None);
    assert_eq!(answer.notice, None);
    assert!(answer.problem.as_deref().is_some_and(|line| line.contains("session-1") && line.contains("git")), "{answer:?}");
}

// spec: edit-notice/never-holds/known-files
#[test]
fn changing_a_known_file_again_reads_no_specs() {
    let project = Project::new();
    project.edit("src/refunds.rs");
    project.edit("README.md");
    let read = project.reads.load(Ordering::SeqCst);
    for _ in 0..20 {
        project.edit("src/refunds.rs");
        project.edit("README.md");
    }
    assert_eq!(project.reads.load(Ordering::SeqCst), read);
}

// spec: edit-notice/never-holds/one-reading
#[test]
fn agents_that_change_one_checkout_at_once_share_a_reading() {
    let project = Project::new();
    write(&project.root, "src/refunds.rs", &format!("{CODE}// shared\n"));
    let answers: Vec<Answer> = std::thread::scope(|scope| {
        ["a", "b", "c", "d"].map(|agent| {
            let project = &project;
            scope.spawn(move || project.ask(NoticeEvent::Edited { files: vec![project.root.join("src/refunds.rs")] }, Some(agent)))
        }).into_iter().map(|thread| thread.join().unwrap()).collect()
    });
    assert!(answers.iter().all(|answer| answer.notice.is_some()), "{answers:?}");
    assert_eq!(project.reads.load(Ordering::SeqCst), 1);
}

/// Every file under `root` with its bytes, but Probata's cache of the marks it read.
fn everything(root: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    let mut found = BTreeMap::new();
    let mut pending = vec![root.to_path_buf()];
    let cache = root.join(".git/probata/cache");
    while let Some(path) = pending.pop() {
        if path == cache {
            continue;
        }
        if path.is_dir() {
            pending.extend(std::fs::read_dir(&path).unwrap().map(|entry| entry.unwrap().path()));
        } else {
            found.insert(path.clone(), std::fs::read(&path).unwrap());
        }
    }
    found
}

// spec: edit-notice/never-holds/read-only
#[test]
fn making_a_notice_changes_nothing_of_the_checkout() {
    use std::os::unix::fs::PermissionsExt;
    // The runner of the specs leaves a trace beside the checkout if anything starts it.
    let project = Project::with(&[
        ("specs/refunds/refunds.feature", &feature("refunds", &REFUND_RULES)),
        ("specs/refunds/adr/refund-what-is-left.md", DECISION),
        ("tools/runner.sh", "#!/bin/sh\n: > \"${0%/*}/../../ran\"\n"),
    ]);
    std::fs::set_permissions(project.root.join("tools/runner.sh"), std::fs::Permissions::from_mode(0o755)).unwrap();
    project.started();
    Project::append(&project.root, "src/refunds.rs");
    commit(&project.root, "Change refunds");
    Project::append(&project.root, "src/invoices.rs");
    let ran = || crate::git_run::RAN.lock().unwrap().iter().filter(|(dir, _)| *dir == project.root).map(|(_, args)| args.clone()).collect::<Vec<_>>();
    let earlier = ran().len();
    let before = everything(&project.root);
    assert!(project.ask(NoticeEvent::Ran, None).notice.is_some());
    assert_eq!(everything(&project.root), before);
    assert!(!project.dir.join("ran").exists(), "the runner of the specs was started");
    let commands = ran().split_off(earlier);
    assert!(!commands.is_empty());
    for args in commands {
        let command = args.iter().find(|arg| !arg.starts_with('-')).unwrap().as_str();
        let reads = ["diff", "hash-object", "ls-tree", "merge-base", "rev-parse", "status", "symbolic-ref"].contains(&command);
        assert!(reads && !args.iter().any(|arg| arg == "-w"), "not a command that only reads: {args:?}");
    }
}

fn detail(project: &Project, query: DetailQuery) -> Result<serde_json::Value, DetailRefused> {
    project.notices.detail(&project.root, std::slice::from_ref(&project.root), &query)
}

fn file(path: &str) -> DetailQuery {
    DetailQuery { file: Some(path.into()), ..DetailQuery::default() }
}

fn rule(reference: &str) -> DetailQuery {
    DetailQuery { rule: Some(reference.into()), ..DetailQuery::default() }
}

// spec: edit-notice/detail/file
#[test]
fn a_file_gives_the_rules_of_its_parts() {
    let partial = "\n  @id:partial @unit\n  Scenario Outline: A partial refund leaves the rest\n    Given an order of <amount>\n    When <refunded> is refunded\n    Then it holds\n\n    Examples:\n      | amount | refunded |\n      | 9731   | 4219     |\n";
    let rules = feature("refunds", &REFUND_RULES) + partial;
    let project = Project::with(&[("specs/refunds/refunds.feature", &rules), ("specs/refunds/adr/refund-what-is-left.md", DECISION)]);
    write(&project.root, "src/refunds.rs", &format!("{CODE}{}", concat!("// ", "spec: refunds/rules/twice\n")));
    let answer = detail(&project, file("src/refunds.rs")).unwrap();
    let text = answer["detail"].as_str().unwrap();
    for held in ["refunds/rules/limit", "refunds/rules/twice", "refunds/rules/reason", "A refund never exceeds what is left", "an order", "What is left is the limit.", "A change re-opens"] {
        assert!(text.contains(held), "{held} is missing from {text}");
    }
    let outline = text.split("\n## ").find(|part| part.starts_with("refunds/rules/partial ")).unwrap();
    for held in ["A partial refund leaves the rest", "State: not-verified\n", "Proven by: unit\n", "an order of <amount>", "Example: ", "9731", "4219"] {
        assert!(outline.contains(held), "{held} is missing from {outline}");
    }
    assert!(text.find("refunds/rules/twice").unwrap() < text.find("refunds/rules/limit").unwrap(), "the rule the file names goes first: {text}");
}

// spec: edit-notice/detail/rule
#[test]
fn a_rule_gives_that_rule_alone() {
    let project = Project::new();
    let answer = detail(&project, rule("refunds/rules/limit")).unwrap();
    let text = answer["detail"].as_str().unwrap();
    assert!(text.contains("A refund never exceeds what is left") && text.contains("Refund what is left"), "{text}");
    assert!(!text.contains("A second refund") && !text.contains("says its reason"), "{text}");
}

fn long_project() -> Project {
    let rules: Vec<_> = (1..=1100).map(|n| (format!("r{n:04}"), "@unit".to_owned(), format!("Rule {n:04} {}", "keeps a very long promise ".repeat(34)))).collect();
    Project::with(&[("specs/refunds/refunds.feature", &feature_of("refunds", &rules))])
}

// spec: edit-notice/detail/pages
// spec: edit-notice/detail/changed-between-pages
#[test]
fn a_long_answer_comes_in_pages() {
    let project = long_project();
    let mut query = file("src/refunds.rs");
    let mut whole = String::new();
    let mut first = None;
    loop {
        let answer = detail(&project, query.clone()).unwrap();
        assert!(serde_json::to_string_pretty(&answer).unwrap().len() <= 32 * 1024);
        whole.push_str(answer["detail"].as_str().unwrap());
        let Some(next) = answer["next"].as_str() else { break };
        first.get_or_insert_with(|| next.to_owned());
        query.next = Some(next.to_owned());
    }
    assert!(whole.len() > 1_000_000, "{}", whole.len());
    for n in 1..=1100 {
        assert_eq!(whole.matches(&format!("## refunds/rules/r{n:04} ")).count(), 1, "rule {n}");
    }
    let feature = project.root.join("specs/refunds/refunds.feature");
    std::fs::write(&feature, std::fs::read_to_string(&feature).unwrap().replace("Rule 0001 ", "Rule one ")).unwrap();
    let refused = detail(&project, DetailQuery { next: first, ..file("src/refunds.rs") }).unwrap_err();
    assert_eq!(refused.code, "specs_changed");
    assert!(refused.message.contains("first page"), "{}", refused.message);
}

// spec: edit-notice/detail/uncovered
#[test]
fn a_file_no_spec_covers_says_so() {
    let answer = detail(&Project::new(), file("README.md")).unwrap();
    assert_eq!(answer["rules"], serde_json::json!([]));
    assert!(answer["detail"].as_str().unwrap().contains("No spec covers"));
}

// spec: edit-notice/detail/refusals
#[test]
fn a_question_it_cannot_answer_is_refused_with_its_reason() {
    let project = Project::new();
    let refused = |query| {
        let refused = detail(&project, query).unwrap_err();
        assert!(!refused.message.is_empty());
        refused.code
    };
    assert_eq!(refused(rule("refunds/rules/none")), "unknown_rule");
    assert_eq!(refused(DetailQuery { rule: Some("refunds/rules/limit".into()), ..file("src/refunds.rs") }), "invalid_input");
    assert_eq!(refused(DetailQuery::default()), "invalid_input");
    assert_eq!(refused(file("/etc/hosts")), "outside_worktree");
    std::fs::remove_file(project.root.join("alondra.toml")).unwrap();
    assert_eq!(refused(file("src/refunds.rs")), "specs_off");
}

// spec: edit-notice/detail/does-not-count
#[test]
fn asking_for_the_detail_does_not_replace_the_notice() {
    let project = Project::new();
    detail(&project, file("src/refunds.rs")).unwrap();
    assert_eq!(project.log.records(), []);
    assert!(about(&project.edit("src/refunds.rs"), "refunds"));
}

// spec: edit-notice/providers/antigravity-system-account
#[test]
fn a_change_held_for_later_is_told_when_collected() {
    let project = Project::new();
    project.started();
    Project::append(&project.root, "src/refunds.rs");
    let ran = project.notices.notice(&project.session, Asked { event: NoticeEvent::Ran, agent: None, cwd: project.root.clone(), later: true }, project.log.clone());
    assert_eq!(ran, Answer::default());
    assert_eq!(project.log.records(), []);
    assert!(about(&project.ask(NoticeEvent::Collect, None).notice, "refunds"));
    assert_eq!(project.ask(NoticeEvent::Collect, None).notice, None);
}
