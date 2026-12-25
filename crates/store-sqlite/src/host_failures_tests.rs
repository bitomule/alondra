//! The failures in a row of a task's hosts and its new sessions in a row outlive a restart.
use super::*;
use crate::testing::{Fixture, execute, seeded};
use alondra_domain_model::FreshSessionCause;
use std::collections::BTreeSet;

// spec: session-recovery/bounded-recovery/count-reads-back [unit]
#[test]
fn the_new_sessions_in_a_row_are_read_back_and_an_older_row_reads_as_none() {
    let fixture = Fixture::new();
    {
        let mut store = DomainStore::open(&fixture.path(), &alondra_domain_rules::Rules).unwrap();
        seeded(&mut store);
        execute(&mut store, &Actor::Orchestrator { generation: 0 }, "title", Command::TitleRequest { request_id: "request-1".into(), title: "Two tasks".into() });
        execute(&mut store, &Actor::Orchestrator { generation: 0 }, "older", Command::CreateTask { priority: Default::default(), plan_items: None, continues: None,
            task_id: "task-2".into(), request_id: "request-1".into(), title: "Older".into(), agent_id: None, review_prs: false, dependencies: BTreeSet::new(), stack: None,
            launch: Some(alondra_domain_model::LaunchPlan::new("node", "/tmp")) });
        execute(&mut store, &Actor::System, "anew", Command::RecordFreshSession { task_id: "task-1".into(), cause: FreshSessionCause::TranscriptDeleted });
    }
    Connection::open(fixture.path()).unwrap()
        .execute("INSERT INTO task_host_failures(task_id,failures) VALUES('task-2','{\"in_row\":2,\"anew\":true}')", []).unwrap();
    let state = DomainStore::open(&fixture.path(), &alondra_domain_rules::Rules).unwrap().load().unwrap();
    let failures = |task: &str| state.tasks[&TaskId::from(task)].host_failures.clone();
    assert_eq!(failures("task-1").new_sessions, 1);
    assert_eq!((failures("task-2").in_row, failures("task-2").new_sessions), (2, 0));
}
