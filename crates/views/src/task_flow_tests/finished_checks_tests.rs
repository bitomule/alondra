use super::*;

// spec: finished-checks/finished-checks/row-says-the-failure [unit]
#[test]
fn the_row_says_that_the_checks_failed_and_who_fixes_them() {
    for (numbers, reason, spanish, english) in [
        (&[7][..], RunningReason::Working, "CI en rojo en #7 · el nodo lo arregla", "CI failing on #7 · its node is fixing it"),
        (&[7, 8], RunningReason::Working, "CI en rojo en 2 PR · el nodo lo arregla", "CI failing on 2 PRs · its node is fixing it"),
        (&[7], RunningReason::Turn, "CI en rojo en #7 · espera su turno", "CI failing on #7 · waits for its turn"),
    ] {
        let state = told_its_checks_failed(numbers, reason);
        for client in [Client::Tui, Client::Ios, Client::Mac] {
            assert_eq!(line(&state, client, Lang::Es), spanish, "{client:?}");
            assert_eq!(line(&state, client, Lang::En), english, "{client:?}");
        }
    }
}

// spec: finished-checks/finished-checks/row-stops-saying-it [unit]
#[test]
fn the_row_stops_saying_that_the_checks_failed_once_it_is_no_longer_so() {
    use alondra_domain_model::{ChecksNews, ChecksRun};
    let seven = || alondra_domain_model::PrId::from("example/repo#7");
    let changes: [(&str, &dyn Fn(&mut DomainState)); 5] = [
        ("a push", &|state| state.pull_requests.get_mut(&seven()).unwrap().head = "5d6e7f80".into()),
        ("the checks passed again", &|state| {
            let checks = state.pr_checks.get_mut(&seven()).unwrap();
            checks.run = ChecksRun::Finished { failed: vec![], optional: vec![] };
            checks.news = ChecksNews::Told;
        }),
        ("the delivery", &|state| {
            state.interactions = fixture().interactions;
            deliver_pr(state, "example/repo#7");
            state.tasks.get_mut(&"t-1".into()).unwrap().final_presentation = Some("i-3".into());
        }),
        ("a merge", &|state| state.pull_requests.get_mut(&seven()).unwrap().state = PrState::Merged),
        ("a close", &|state| state.pull_requests.get_mut(&seven()).unwrap().state = PrState::Closed),
    ];
    for (name, change) in changes {
        let mut state = told_its_checks_failed(&[7], RunningReason::Working);
        assert_eq!(line(&state, Client::Tui, Lang::Es), "CI en rojo en #7 · el nodo lo arregla");
        change(&mut state);
        for client in [Client::Tui, Client::Ios, Client::Mac] {
            let line = active_rows(&state, &LiveSnapshot::default(), client, Lang::Es).into_iter()
                .map(|(_, row)| format!("{} {}", row.title, row.subtitle.unwrap_or_default())).collect::<Vec<_>>().join("\n");
            assert!(!line.contains("CI en rojo"), "after {name} {client:?} shows: {line}");
        }
    }
}
