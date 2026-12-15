//! What looking for the open selection changes costs the store, which does it on every change of the domain.
use super::*;

fn store(root: &crate::test_support::Directory) -> DomainStore {
    std::fs::create_dir_all(&**root).unwrap();
    DomainStore::open(&root.join("alondra.db"), &alondra_domain_rules::Rules).unwrap()
}

fn step(store: &DomainStore, sequence_task: usize, transition: &str, phase: &str) {
    store.conn.execute("PRAGMA foreign_keys=OFF", []).unwrap();
    store.conn.execute(
        "INSERT INTO provider_transition_steps(transition_id,task_id,phase,at,facts) VALUES(?1,?2,?3,0,'{}')",
        params![transition, format!("task-{sequence_task}"), phase],
    ).unwrap();
}

#[test]
fn the_open_transitions_are_found_without_reading_every_step_for_each_task() {
    let root = crate::test_support::Directory::new();
    let store = store(&root);
    for task in 0..300 {
        for phase in ["requested", "draining", "done"] {
            step(&store, task, &format!("move-{task}"), phase);
        }
    }
    step(&store, 300, "move-open", "requested");
    step(&store, 300, "move-open", "draining");

    let plan: Vec<String> = store.conn.prepare(&format!("EXPLAIN QUERY PLAN {}", provider_transition::OPEN_TRANSITION_IDS)).unwrap()
        .query_map([], |row| row.get::<_, String>(3)).unwrap().collect::<rusqlite::Result<_>>().unwrap();
    assert!(plan.iter().all(|line| !line.starts_with("SCAN")), "a full scan of the steps for every task: {plan:?}");

    let open: Vec<String> = store.conn.prepare(provider_transition::OPEN_TRANSITION_IDS).unwrap()
        .query_map([], |row| row.get(0)).unwrap().collect::<rusqlite::Result<_>>().unwrap();
    assert_eq!(open, ["move-open"], "only the change that was not done or aborted is open");
}
