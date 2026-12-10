//! The update Alondra planned of a pull request's branch outlives a restart.
use super::*;
use crate::testing::{Fixture, agent, execute, seeded};

const OLD: &str = "1111111111111111111111111111111111111111";
const NEW: &str = "2222222222222222222222222222222222222222";

// spec: branch-update.refresh-record/survives-a-restart
// spec: branch-update.combined-read/later-settled-update-names-only-what-it-added
#[test]
fn a_planned_update_is_read_back_after_the_store_is_opened_again() {
    let fixture = Fixture::new();
    let pr = hosted_pr_id("github.com", "ana/lumo", 7);
    {
        let mut store = DomainStore::open(&fixture.path(), &alondra_domain_rules::Rules).unwrap();
        seeded(&mut store);
        execute(&mut store, &agent(), "register", Command::RegisterPr {
            task_id: "task-1".into(), pr_id: pr.clone(), host: "github.com".into(), repository: "ana/lumo".into(), number: 7,
            head: OLD.into(), base: "main".into(), allowed_methods: vec![MergeMethod::Squash], branch: None,
        });
        execute(&mut store, &Actor::System, "plan", Command::RecordBranchRefresh { pr_id: pr.clone(), from_head: OLD.into(), to_head: NEW.into(), added: Some("the suite billing/unit".into()) });
    }
    let mut store = DomainStore::open(&fixture.path(), &alondra_domain_rules::Rules).unwrap();
    let state = store.load().unwrap();
    assert_eq!(state.branch_refreshes.get(&pr), Some(&BranchRefresh {
        pr_id: pr.clone(), from_head: OLD.into(), to_head: NEW.into(), state: BranchRefreshState::Planned,
        added: Some("the suite billing/unit".into()) }));
    execute(&mut store, &Actor::System, "observe", Command::ObservePrState {
        pr_id: pr.clone(), head: NEW.into(), base: "main".into(), state: PrState::Open, merged_head: None });
    assert_eq!(store.load().unwrap().branch_refreshes[&pr].state, BranchRefreshState::Pushed);
}
