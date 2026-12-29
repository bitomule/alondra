use super::*;

// spec: spec-summaries/result/required [unit]
#[tokio::test]
async fn http_a_final_result_without_a_summary_goes_back_to_its_agent() {
    for work in ["a report", "an open pull request", "a report that proposes a plan", "the corrected result of a card the user asked about"] {
        let mut fixture = Fixture::start().await;
        let command = if work == "an open pull request" {
            fixture.registered_pr().await;
            present_pr(json!({"kind":"pull_request", "pr_id":"pr-1", "head":REGISTERED}))
        } else {
            fixture.task("pr-task", false).await;
            report("pr-delivery")
        };
        let mut envelope = fixture.envelope(command);
        if work == "a report that proposes a plan" {
            envelope["command"]["card"]["plan"] = json!("- [ ] Build it");
        }
        if work == "the corrected result of a card the user asked about" {
            fixture.producer(false, json!({"kind":"ask_question", "interaction_id":"asked", "scope":{"kind":"task", "task_id":"pr-task"},
                "recipient":{"kind":"user"}, "body":"Which answer?", "blocking":false, "options":[{"id":"yes", "label":"Yes"}, {"id":"no", "label":"No"}]})).await;
            fixture.user(json!({"kind":"request_clarification", "interaction_id":"asked", "reason":"unclear", "text":null}));
            envelope["command"]["card"]["replaces"] = json!("asked");
        }
        envelope["expected_revision"] = json!(0);
        let summary = envelope["command"]["card"].as_object_mut().unwrap().remove("summary").expect("the fixture writes one");
        let before = fixture.domain.state().unwrap().tasks[&"pr-task".into()].state;

        let (status, refusal) = fixture.post(&fixture.agent, &envelope).await;

        assert!(status.is_client_error(), "{work}: {status} {refusal}");
        assert_eq!((refusal["code"].as_str(), refusal["subject"].as_str()), (Some("summary_required"), Some("summary")), "{work}: {refusal}");
        let message = refusal["message"].as_str().unwrap();
        assert!(["headline", "why", "one to six blocks"].iter().all(|part| message.contains(part)), "{message}");
        let state = fixture.domain.state().unwrap();
        assert!(!state.interactions.contains_key(&"pr-delivery".into()), "{work}");
        assert_eq!(state.tasks[&"pr-task".into()].state, before, "{work}");

        envelope["command"]["card"]["summary"] = summary;
        let (status, body) = fixture.post(&fixture.agent, &envelope).await;
        assert_eq!(status, StatusCode::OK, "{work}, with its summary: {body}");
        fixture.finish().await;
    }
}

// spec: spec-summaries/result/not-needed [unit]
#[tokio::test]
async fn http_what_reaches_no_review_card_needs_no_summary() {
    for (is_final, nothing_to_review) in [(false, false), (true, true)] {
        let mut fixture = Fixture::start().await;
        fixture.task("pr-task", false).await;
        let mut envelope = fixture.envelope(report("pr-delivery"));
        envelope["command"]["is_final"] = json!(is_final);
        envelope["command"]["nothing_to_review"] = json!(nothing_to_review);
        envelope["command"]["card"]["kind"] = json!(if is_final { "review" } else { "know" });
        envelope["command"]["card"].as_object_mut().unwrap().remove("summary");
        envelope["expected_revision"] = json!(0);
        let (status, body) = fixture.post(&fixture.agent, &envelope).await;
        assert_eq!(status, StatusCode::OK, "final {is_final}: {body}");
        fixture.finish().await;
    }
}

// spec: spec-summaries/result/older-session [unit]
#[tokio::test]
async fn http_an_agent_whose_tools_are_older_than_alondra_can_still_deliver() {
    let mut fixture = Fixture::start().await;
    fixture.task("pr-task", false).await;
    let mut envelope = fixture.envelope(report("pr-delivery"));
    envelope["command"]["card"].as_object_mut().unwrap().remove("summary");
    envelope["expected_revision"] = json!(0);
    let (_, refusal) = fixture.post_with(&node_of(env!("CARGO_PKG_VERSION")), &fixture.agent, &envelope).await.unwrap();
    assert_eq!(refusal["code"], "summary_required", "{refusal}");
    let (status, body) = fixture.post_with(&node_of("0.0.1"), &fixture.agent, &envelope).await.unwrap();
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(fixture.domain.state().unwrap().interactions[&"pr-delivery".into()].body, "Detail of the work");
    fixture.finish().await;
}
