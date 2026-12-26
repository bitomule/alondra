//! The texts the editor gets: the edit over the proposal over the commit, in parts.
use crate::spec_editor::{current, parts};
use crate::views::VIEW_BUDGET_BYTES;
use alondra_domain_model::specs::{self, EditedFile, Files, NoImages, SpecDirs, UserSpecEdit};
use alondra_domain_model::{DomainState, SpecCheck, SpecContent, SpecDraft, SpecLevel, Task, TaskId};
use alondra_engine_ports::spec_worktrees::{FileBytes, SpecSource, SpecWorktrees};
use alondra_view_model::spec_editor::SpecFileText;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

const COMMITTED: &str = "specs/billing/committed.feature";
const PROPOSED: &str = "specs/billing/proposed.feature";
const EDITED: &str = "specs/billing/edited.feature";

#[derive(Clone)]
struct Tree(BTreeMap<String, Vec<u8>>);

impl Files for Tree {
    fn paths(&self) -> Vec<String> { self.0.keys().cloned().collect() }
    fn read(&self, path: &str) -> Option<Vec<u8>> { self.0.get(path).cloned() }
}

struct Committed(Tree);

impl SpecWorktrees for Committed {
    fn own(&self, _: &DomainState, _: &TaskId) -> Option<PathBuf> { Some("/worktree".into()) }
    fn repository(&self, _: &DomainState, _: &TaskId) -> Option<PathBuf> { None }
    fn all(&self, _: &DomainState, _: &TaskId) -> Vec<PathBuf> { vec![] }
    fn head(&self, _: &Path) -> Result<SpecSource, String> { Ok(Box::new(self.0.clone())) }
    fn base(&self, _: &Path) -> Result<SpecSource, String> { Ok(Box::new(self.0.clone())) }
    fn head_commit(&self, _: &Path) -> Result<String, String> { Ok("0".repeat(40)) }
    fn commit(&self, root: &Path, _: &str) -> Result<SpecSource, String> { self.head(root) }
    fn base_commit(&self, _: &Path, commit: &str) -> Result<String, String> { Ok(commit.to_owned()) }
    fn merge_base(&self, _: &Path, commit: &str, _: &str) -> Result<String, String> { Ok(commit.to_owned()) }
    fn changed(&self, _: &Path, _: &str, _: &str) -> Result<Vec<String>, String> { Ok(vec![]) }
    fn uncommitted(&self, _: &Path) -> Result<Vec<String>, String> { Ok(vec![]) }
    fn settings(&self, _: &Path) -> Result<Option<Vec<u8>>, String> { Ok(None) }
    fn file(&self, _: &Path, _: &str, _: usize) -> Result<Vec<u8>, String> { Err("the editor never reads the disk".into()) }
    fn write(&self, _: &Path, _: &FileBytes) -> Result<BTreeMap<String, String>, String> { Err("the editor never writes".into()) }
}

fn state() -> DomainState {
    let mut state = DomainState::new("epoch");
    let mut task: Task = serde_json::from_value(serde_json::json!({
        "id": "t", "request_id": "r", "agent_id": null, "title": "T", "state": "running", "revision": 1, "started": true,
        "review_prs": false, "final_presentation": null, "pr_id": null, "dependencies": [], "documents": {}, "archived": false
    })).unwrap();
    let dirs = SpecDirs { specs: "specs".into(), decisions: None, reference: None, probata: true };
    let text = |text: &str| Some(SpecContent::Text(text.into()));
    task.specs.draft = Some(SpecDraft {
        level: SpecLevel::Light, revision: 1, edited: false, summary: None,
        files: [(PROPOSED.to_owned(), text("proposed\n")), (EDITED.to_owned(), text("proposed edit base\n"))].into(),
        check: SpecCheck { dirs, ..SpecCheck::default() },
    });
    let edited = EditedFile { text: "edited\n".into(), from: specs::fingerprint_of(Some(b"proposed edit base\n")), removed: false };
    task.specs.edit = Some(UserSpecEdit { version: 2, files: [(EDITED.to_owned(), edited)].into(), user_id: "u".into(), saved_at: 1, check: None });
    state.tasks.insert("t".into(), task);
    state
}

// spec: task-specs-screen/spec-editor/opens-the-text-of-the-task [unit]
#[test]
fn a_file_opens_with_the_edit_over_the_proposal_over_the_commit() {
    let tree = Tree([(COMMITTED, "committed\n"), (PROPOSED, "older\n"), ("src/main.rs", "fn main() {}\n"),
        ("specs/billing/committed.toml", "depends = []\n"), ("specs/billing/boundary.toml", "depends = []\n"), ("specs/probata.toml", "[method.unit]\n")]
        .into_iter().map(|(path, text)| (path.to_owned(), text.as_bytes().to_vec())).collect());
    let (_, files) = current(&Committed(tree), &NoImages, &state(), &"t".into()).unwrap();
    let texts: Vec<(&str, &str, bool)> = files.iter().map(|file| (file.path.as_str(), file.text.as_str(), file.stale)).collect();
    assert_eq!(texts, [(COMMITTED, "committed\n", false), ("specs/billing/committed.toml", "depends = []\n", false), (EDITED, "edited\n", false),
        (PROPOSED, "proposed\n", false), ("specs/probata.toml", "[method.unit]\n", false)]);
}

// spec: task-specs-screen/spec-editor/a-large-project-opens [unit]
#[test]
fn the_specs_of_a_large_project_arrive_in_parts_with_the_asked_file_first() {
    let files: Vec<SpecFileText> = (0..200).map(|n| SpecFileText {
        path: format!("specs/billing/{n:03}.feature"), text: "a line of a spec\n".repeat(600), from: String::new(), edited: false, stale: false, removed: false,
    }).collect();
    assert!(files.iter().map(|file| file.text.len()).sum::<usize>() > 2_000_000);
    let asked = "specs/billing/150.feature";
    let sent = parts(files, Some(asked), VIEW_BUDGET_BYTES - 4 * 1024);
    assert!(sent.len() <= 4, "{}", sent.len());
    assert_eq!(sent[0][0].path, asked);
    assert_eq!(sent.iter().map(Vec::len).sum::<usize>(), 200);
    assert!(sent.iter().all(|part| serde_json::to_vec(part).unwrap().len() <= VIEW_BUDGET_BYTES));
}
