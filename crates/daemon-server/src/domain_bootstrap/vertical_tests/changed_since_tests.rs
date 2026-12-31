use super::*;
use alondra_domain_model::{AcceptanceState, Compared, Difference, Instruction, MergeFailure};
use alondra_engine_doubles::branch_refresh::ScriptedRefresher;
use alondra_engine_ports::branch_refresh::BranchRefresher;

fn differs(files: &[&str], specs: u32, conflicts: &[&str]) -> Compared {
    let owned = |list: &[&str]| list.iter().map(|path| (*path).to_owned()).collect();
    Compared::Changed(Difference { files: owned(files), specs, conflicts: owned(conflicts) })
}

fn refunds_changed() -> Compared {
    differs(&["src/refunds.rs"], 0, &[])
}

impl Fixture {
    /// Git answers `compared` for every comparison with an accepted head.
    fn git_compares(&self, compared: Compared) {
        let git = Arc::new(ScriptedRefresher::default());
        git.compares(compared);
        self.domain.ports().provide::<dyn BranchRefresher>(git);
    }

    /// The user accepted pull request 7 at `REGISTERED` and Alondra handed it back.
    async fn accepted_and_handed_back() -> Self {
        let mut fixture = Self::start().await;
        fixture.registered_pr().await;
        let (status, body) = fixture.present_as_mcp(json!({"kind":"pull_request", "pr_id":"pr-1", "head":REGISTERED})).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        let target = json!({"kind":"pull_request", "pr_id":fixture.pr_id(), "head":REGISTERED});
        fixture.user(json!({"kind":"accept_delivery", "presentation_id":"pr-delivery", "targets":[target.clone()]}));
        let hand_back: CommandEnvelope = serde_json::from_value(fixture.envelope(json!({"kind":"submit_feedback", "presentation_id":"pr-delivery",
            "targets":[target], "body":"Its checks failed", "instruction":Instruction::Conflicts,
            "merge_failure":MergeFailure { number: 7, reason: "its checks failed".into() }, "attachments":[]}))).unwrap();
        fixture.domain.execute(&Actor::System, &hand_back, None, || Ok(())).unwrap();
        assert!(matches!(fixture.acceptance(), AcceptanceState::Returned { .. }));
        fixture
    }

    fn acceptance(&self) -> AcceptanceState {
        let state = self.domain.state().unwrap();
        state.accepted_merge(&self.pr_id()).expect("the user accepted it").state.clone()
    }

    /// The node delivers pull request 7 again at `head`, which GitHub reports.
    async fn delivers_again(&mut self, head: &str, tools: Option<&'static str>) -> (StatusCode, Value) {
        self.pr_view.answer(Some(github_at(head)));
        let mut command = present_pr(json!({"kind":"pull_request", "pr_id":"pr-1", "head":head}));
        command["interaction_id"] = json!("pr-again");
        let mut envelope = self.envelope(command);
        envelope["expected_revision"] = json!(0);
        match tools {
            Some(version) => self.post_with(&node_of(version), &self.agent, &envelope).await.unwrap(),
            None => self.post(&self.agent, &envelope).await,
        }
    }

    fn cards_waiting(&self) -> usize {
        alondra_domain_model::ReadIndex::build(&self.domain.state().unwrap()).cards().len()
    }
}

// spec: merge-queue/standing-acceptance/what-counts-as-a-change-when-the-head-is-another
#[tokio::test]
async fn http_delivering_another_head_keeps_or_ends_the_acceptance_by_what_git_says() {
    const LOCK: &str = "MODULE.bazel.lock";
    for (difference, compared) in [
        ("rebased with no other change", Compared::Unchanged),
        ("main merged in with no other change", Compared::Unchanged),
        ("only ledger entries", Compared::Unchanged),
        ("one line of src/refunds.rs", refunds_changed()),
        ("only a spec", differs(&["specs/billing/refunds.feature"], 1, &[])),
        ("only spaces", refunds_changed()),
        ("a resolved conflict in the lock", differs(&[LOCK], 0, &[LOCK])),
    ] {
        let mut fixture = Fixture::accepted_and_handed_back().await;
        fixture.git_compares(compared.clone());
        let changed = compared != Compared::Unchanged;
        // A change needs the agent's words, which older tools do not send.
        let (status, body) = fixture.delivers_again(PUSHED, changed.then_some("0.0.1")).await;
        assert_eq!(status, StatusCode::OK, "{difference}: {body}");
        if changed {
            assert!(matches!(fixture.acceptance(), AcceptanceState::Ended { changed: true, .. }), "{difference}");
            assert_eq!(fixture.cards_waiting(), 1, "{difference}: a new delivery card waits");
            assert_eq!(fixture.domain.state().unwrap().interactions[&"pr-again".into()].card.since_accepted[0].compared, compared);
        } else {
            assert_eq!(fixture.acceptance(), AcceptanceState::Stands, "{difference}");
            assert_eq!(fixture.cards_waiting(), 0, "{difference}: no card waits");
        }
        fixture.finish().await;
    }
}

// spec: delivery-card/changed-since-accepted/a-changed-delivery-without-the-agent-s-words-is-refused
#[tokio::test]
async fn http_a_changed_delivery_without_the_agents_words_is_refused_and_makes_no_card() {
    let mut fixture = Fixture::accepted_and_handed_back().await;
    fixture.git_compares(refunds_changed());
    let (status, refusal) = fixture.delivers_again(PUSHED, None).await;
    assert!(status.is_client_error(), "{status} {refusal}");
    assert_eq!((refusal["code"].as_str(), refusal["subject"].as_str()), (Some("changed_since_accepted_required"), Some("changed_since_accepted")), "{refusal}");
    for named in ["example/project#7", REGISTERED, "src/refunds.rs"] {
        assert!(refusal["message"].as_str().unwrap().contains(named), "{named}: {refusal}");
    }
    assert!(!fixture.domain.state().unwrap().interactions.contains_key(&"pr-again".into()), "no card is created");
    fixture.finish().await;
}

// spec: delivery-card/changed-since-accepted/who-needs-no-words
#[tokio::test]
async fn http_who_needs_no_words_delivers_without_them() {
    // Never accepted.
    let mut fixture = Fixture::start().await;
    fixture.registered_pr().await;
    fixture.git_compares(refunds_changed());
    let (status, body) = fixture.present_as_mcp(json!({"kind":"pull_request", "pr_id":"pr-1", "head":REGISTERED})).await;
    assert_eq!(status, StatusCode::OK, "never accepted: {body}");
    fixture.finish().await;
    for (delivery, compared, tools) in [
        ("nothing changed", Compared::Unchanged, None),
        ("cannot be compared", Compared::Unreadable, None),
        ("older tools", refunds_changed(), Some("0.0.1")),
    ] {
        let mut fixture = Fixture::accepted_and_handed_back().await;
        fixture.git_compares(compared);
        let (status, body) = fixture.delivers_again(PUSHED, tools).await;
        assert_eq!(status, StatusCode::OK, "{delivery}: {body}");
        fixture.finish().await;
    }
}
