use super::*;

// spec: github-reads/delivery-wait/held-delivery-waits [unit]
#[test]
fn a_task_whose_delivery_githubs_limit_held_back_says_it_waits_for_github_and_resumes_by_itself() {
    let state = running(RunningReason::Github);
    assert_eq!(line(&state, Client::Tui, Lang::En), "Queued · waits for GitHub · resumes by itself");
    assert_eq!(line(&state, Client::Tui, Lang::Es), "En cola · espera a GitHub · se reanuda sola");
}
