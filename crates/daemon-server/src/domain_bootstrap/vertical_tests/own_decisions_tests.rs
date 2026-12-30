use super::*;

// spec: delivery-card/own-decisions/must-answer
#[tokio::test]
async fn http_a_final_result_that_does_not_say_what_was_decided_goes_back_to_its_agent() {
    for work in ["a final report", "an open pull request"] {
        let mut fixture = Fixture::start().await;
        let command = if work == "an open pull request" {
            fixture.registered_pr().await;
            present_pr(json!({"kind":"pull_request", "pr_id":"pr-1", "head":REGISTERED}))
        } else {
            fixture.task("pr-task", false).await;
            report("pr-delivery")
        };
        let mut envelope = fixture.envelope(command);
        envelope["expected_revision"] = json!(0);
        envelope["command"]["card"].as_object_mut().unwrap().remove("own_decisions");

        let (status, refusal) = fixture.post(&fixture.agent, &envelope).await;

        assert!(status.is_client_error(), "{work}: {status} {refusal}");
        assert_eq!((refusal["code"].as_str(), refusal["subject"].as_str()), (Some("own_decisions_required"), Some("own_decisions")), "{work}: {refusal}");
        assert!(refusal["message"].as_str().unwrap().contains("An empty list means nothing was decided"), "{refusal}");
        assert!(!fixture.domain.state().unwrap().interactions.contains_key(&"pr-delivery".into()), "{work}");
        envelope["command"]["card"]["own_decisions"] = json!([]);
        let (status, body) = fixture.post(&fixture.agent, &envelope).await;
        assert_eq!(status, StatusCode::OK, "{work}: {body}");
        fixture.finish().await;
    }
}

// spec: delivery-card/own-decisions/not-asked
#[tokio::test]
async fn http_what_has_nothing_to_say_needs_no_list() {
    for (is_final, nothing_to_review, tools) in [(false, false, None), (true, true, None), (true, false, Some("0.0.1"))] {
        let mut fixture = Fixture::start().await;
        fixture.task("pr-task", false).await;
        let mut envelope = fixture.envelope(report("pr-delivery"));
        envelope["command"]["is_final"] = json!(is_final);
        envelope["command"]["nothing_to_review"] = json!(nothing_to_review);
        envelope["command"]["card"]["kind"] = json!(if is_final { "review" } else { "know" });
        envelope["command"]["card"].as_object_mut().unwrap().remove("own_decisions");
        envelope["expected_revision"] = json!(0);
        let (status, body) = match tools {
            Some(version) => fixture.post_with(&node_of(version), &fixture.agent, &envelope).await.unwrap(),
            None => fixture.post(&fixture.agent, &envelope).await,
        };
        assert_eq!(status, StatusCode::OK, "final {is_final}: {body}");
        fixture.finish().await;
    }
}
