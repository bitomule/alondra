//! The answer Claude gets for a decision it asked, built from the request as it asked it: the tool
//! runs with the input Claude gave it, Claude's questions get their answers by question text, a
//! form its values. Nothing else widens what Claude may do.
use alondra_agent_protocol::Decision as WireDecision;
use alondra_provider_contract::AdapterError;
use alondra_store::{Decision, DecisionKind};
use serde_json::Value;

/// What Claude reads when a newer plan of its own replaced the one it asked to leave plan mode with.
const SUPERSEDED_PLAN: &str = "A newer plan replaces this request; wait for its review";

pub(crate) fn answer(kind: DecisionKind, payload: &Value, decision: &Decision) -> Result<WireDecision, AdapterError> {
    let input = || payload.get("input").and_then(Value::as_object).cloned().ok_or(AdapterError::InvalidObservation);
    Ok(match (decision, kind) {
        (Decision::Allow, DecisionKind::Permission | DecisionKind::Plan) => WireDecision::Allow { updated_input: input()? },
        (Decision::Answers { answers }, DecisionKind::Question) => {
            let mut updated_input = input()?;
            let questions = updated_input.get("questions").and_then(Value::as_array).ok_or(AdapterError::InvalidObservation)?;
            if questions.len() != answers.len() {
                return Err(AdapterError::InvalidObservation);
            }
            let answered = questions
                .iter()
                .zip(answers)
                .map(|(question, answer)| {
                    let text = question.get("question").and_then(Value::as_str).ok_or(AdapterError::InvalidObservation)?;
                    Ok((text.to_owned(), Value::String(answer.clone())))
                })
                .collect::<Result<serde_json::Map<_, _>, AdapterError>>()?;
            updated_input.insert("answers".into(), Value::Object(answered));
            WireDecision::Allow { updated_input }
        }
        (Decision::Deny { message }, DecisionKind::Permission | DecisionKind::Question | DecisionKind::Plan) => WireDecision::Deny { message: message.clone() },
        (Decision::Accept { text, content }, DecisionKind::Elicitation) => WireDecision::Accept {
            content: Some(alondra_core::model::elicitation::elicitation_content(payload.get("requestedSchema").unwrap_or(&Value::Null), text, content.as_ref())),
        },
        (Decision::Decline, DecisionKind::Elicitation) => WireDecision::Decline {},
        (Decision::Superseded, DecisionKind::Plan) => WireDecision::Deny { message: SUPERSEDED_PLAN.into() },
        (Decision::HandedOver, DecisionKind::Plan) => WireDecision::Deny { message: alondra_store::HANDED_OVER_PLAN.into() },
        _ => return Err(AdapterError::InvalidObservation),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use alondra_agent_protocol::{Action, DecisionKind as WireKind};
    use alondra_store::DecisionRequest;
    use serde_json::json;

    fn respond_action(epoch: u64, request: &DecisionRequest, decision: &Decision) -> Result<Action, AdapterError> {
        alondra_provider_host::respond_action::<crate::Claude>(epoch, request, decision)
    }

    fn request(kind: DecisionKind, payload: serde_json::Value) -> DecisionRequest {
        let tool_use = (kind != DecisionKind::Elicitation).then(|| "toolu_1".to_owned());
        DecisionRequest::new("decision-1".into(), tool_use, kind, serde_json::to_vec(&payload).unwrap()).unwrap()
    }
    fn decided(action: Action) -> (u64, WireKind, Option<String>, WireDecision) {
        let Action::Respond { request_id, epoch, kind, tool_use_id, decision, .. } = action else { panic!("{action:?}") };
        assert_eq!(request_id.0, "decision-1");
        (epoch, kind, tool_use_id, decision)
    }

    #[test]
    fn an_allowed_tool_runs_with_the_input_claude_asked_for_and_a_denial_carries_its_message() {
        let asked = request(DecisionKind::Permission, json!({"tool": "Bash", "input": {"command": "make test", "timeout": 5}, "request": {}}));
        let (epoch, kind, tool_use, decision) = decided(respond_action(9, &asked, &Decision::Allow).unwrap());
        assert_eq!((epoch, kind, tool_use.as_deref()), (9, WireKind::Permission, Some("toolu_1")));
        assert_eq!(decision, WireDecision::Allow { updated_input: json!({"command": "make test", "timeout": 5}).as_object().unwrap().clone() });
        let denied = decided(respond_action(9, &asked, &Decision::Deny { message: "The user denied it".into() }).unwrap()).3;
        assert_eq!(denied, WireDecision::Deny { message: "The user denied it".into() });
        assert!(matches!(respond_action(9, &asked, &Decision::Decline), Err(AdapterError::InvalidObservation)), "a form answer does not answer a tool");
    }

    #[test]
    fn claudes_questions_get_their_answers_by_question_text() {
        let questions = json!([{"question": "Which color?", "options": [{"label": "Red"}]}, {"question": "Which sizes?", "multiSelect": true, "options": []}]);
        let asked = request(DecisionKind::Question, json!({"tool": "AskUserQuestion", "input": {"questions": questions}, "request": {}}));
        let answers = Decision::Answers { answers: vec!["Red".into(), "Small, Large".into()] };
        let decision = decided(respond_action(4, &asked, &answers).unwrap()).3;
        let expected = json!({"questions": questions, "answers": {"Which color?": "Red", "Which sizes?": "Small, Large"}});
        assert_eq!(decision, WireDecision::Allow { updated_input: expected.as_object().unwrap().clone() });
        let short = Decision::Answers { answers: vec!["Red".into()] };
        assert!(matches!(respond_action(4, &asked, &short), Err(AdapterError::InvalidObservation)), "every question needs its answer");
    }

    fn accept(text: &str, content: Option<serde_json::Value>) -> Decision {
        Decision::Accept { text: text.into(), content: content.map(|content| content.as_object().unwrap().clone()) }
    }

    #[test]
    fn an_accepted_form_carries_the_values_the_user_filled_and_a_declined_one_nothing() {
        let schema = json!({"type": "object", "properties": {"name": {"type": "string", "title": "Name"}, "count": {"type": "integer"}}});
        let asked = request(DecisionKind::Elicitation, json!({"serverName": "fixture", "message": "Which?", "requestedSchema": schema}));
        let filled = json!({"name": "Ada", "count": 3});
        let (_, kind, tool_use, decision) = decided(respond_action(2, &asked, &accept("", Some(filled.clone()))).unwrap());
        assert_eq!((kind, tool_use), (WireKind::Elicitation, None));
        assert_eq!(decision, WireDecision::Accept { content: filled.as_object().cloned() });
        assert_eq!(decided(respond_action(2, &asked, &accept("name: Ada\ncount: 3", None)).unwrap()).3,
            WireDecision::Accept { content: Some(serde_json::Map::new()) }, "words never fill a form of several fields");
        assert_eq!(decided(respond_action(2, &asked, &Decision::Decline).unwrap()).3, WireDecision::Decline {});
        assert!(matches!(respond_action(2, &asked, &Decision::Allow), Err(AdapterError::InvalidObservation)));
    }

    #[test]
    fn a_yes_or_no_field_takes_only_the_value_the_user_set_never_their_words() {
        let asked = request(DecisionKind::Elicitation, json!({"serverName": "fixture", "message": "Remember this device?",
            "requestedSchema": {"type": "object", "properties": {"remember": {"type": "boolean"}}}}));
        for words in ["vale", "ok", "Sí, claro", "yes", "1"] {
            assert_eq!(decided(respond_action(2, &asked, &accept(words, None)).unwrap()).3, WireDecision::Accept { content: Some(serde_json::Map::new()) }, "{words}");
        }
        assert_eq!(decided(respond_action(2, &asked, &accept("vale", Some(json!({"remember": true})))).unwrap()).3,
            WireDecision::Accept { content: json!({"remember": true}).as_object().cloned() });
    }

    #[test]
    fn words_fill_only_a_form_of_one_text_field() {
        let form = |field: serde_json::Value| request(DecisionKind::Elicitation, json!({"serverName": "fixture", "message": "?",
            "requestedSchema": {"type": "object", "properties": {"value": field}}}));
        let content = |asked: &DecisionRequest, words: &str| match decided(respond_action(2, asked, &accept(words, None)).unwrap()).3 {
            WireDecision::Accept { content } => content.unwrap(),
            other => panic!("{other:?}"),
        };
        assert_eq!(content(&form(json!({"type": "string", "title": "Token"})), "ghp_123"), *json!({"value": "ghp_123"}).as_object().unwrap());
        assert_eq!(content(&form(json!({"type": "string"})), ""), serde_json::Map::new(), "no words, no value");
        for field in [json!({"type": "integer"}), json!({"type": "number"}), json!({"type": "string", "enum": ["a", "b"]})] {
            assert_eq!(content(&form(field.clone()), "5 min"), serde_json::Map::new(), "{field}");
        }
    }
}
