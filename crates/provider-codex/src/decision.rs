//! The answer Codex gets for a decision it asked, built from the request as it asked it: the tool
//! runs with the input Codex gave it, Codex's questions get their answers by question id, a form
//! its values. Nothing else widens what Codex may do.
use alondra_agent_protocol::Decision as WireDecision;
use alondra_provider_contract::AdapterError;
use alondra_store::{Decision, DecisionKind};
use serde_json::Value;

pub(crate) fn answer(kind: DecisionKind, payload: &Value, decision: &Decision) -> Result<WireDecision, AdapterError> {
    Ok(match (decision, kind) {
        (Decision::Allow, DecisionKind::Permission | DecisionKind::Plan) => WireDecision::Allow { updated_input: serde_json::Map::new() },
        (Decision::Answers { answers }, DecisionKind::Question) => {
            let questions = payload.pointer("/native/questions").and_then(Value::as_array).ok_or(AdapterError::InvalidObservation)?;
            if questions.len() != answers.len() { return Err(AdapterError::InvalidObservation); }
            let answered = questions.iter().zip(answers).map(|(question, answer)| {
                let id = question.get("id").and_then(Value::as_str).ok_or(AdapterError::InvalidObservation)?;
                Ok((id.to_owned(), serde_json::json!({"answers": [answer]})))
            }).collect::<Result<serde_json::Map<_, _>, AdapterError>>()?;
            let updated_input = serde_json::Map::from_iter([("answers".into(), Value::Object(answered))]);
            WireDecision::Allow { updated_input }
        }
        (Decision::Deny { message }, DecisionKind::Permission | DecisionKind::Question | DecisionKind::Plan) => WireDecision::Deny { message: message.clone() },
        (Decision::Accept { text, content }, DecisionKind::Elicitation) => WireDecision::Accept {
            content: Some(alondra_core::model::elicitation::elicitation_content(payload.pointer("/native/requestedSchema").unwrap_or(&Value::Null), text, content.as_ref())),
        },
        (Decision::Decline, DecisionKind::Elicitation) => WireDecision::Decline {},
        (Decision::Superseded | Decision::HandedOver, DecisionKind::Plan) => WireDecision::Superseded {},
        _ => return Err(AdapterError::InvalidObservation),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use alondra_agent_protocol::Action;
    use alondra_store::DecisionRequest;
    use serde_json::json;

    fn respond_action(epoch: u64, request: &DecisionRequest, decision: &Decision) -> Result<Action, AdapterError> {
        alondra_provider_host::respond_action::<crate::Codex>(epoch, request, decision)
    }
    fn asked(kind: DecisionKind, payload: serde_json::Value) -> DecisionRequest {
        DecisionRequest::new("number:77".into(), Some("item".into()), kind, serde_json::to_vec(&payload).unwrap()).unwrap()
    }
    #[test]
    fn question_answers_use_native_question_ids_and_preserve_exact_callback_identity() {
        let request = asked(DecisionKind::Question, json!({"provider":"codex","method":"item/tool/requestUserInput","native":{"questions":[{"id":"language","question":"Language?"},{"id":"size","question":"Size?"}]}}));
        let action = respond_action(9, &request, &Decision::Answers { answers: vec!["English".into(), "Large".into()] }).unwrap();
        let Action::Respond { request_id, epoch, tool_use_id, decision, asked, .. } = action else { panic!("expected response") };
        assert_eq!(request_id.0, "number:77"); assert_eq!(epoch, 9); assert_eq!(tool_use_id.as_deref(), Some("item"));
        assert_eq!(decision, WireDecision::Allow { updated_input: json!({"answers":{"language":{"answers":["English"]},"size":{"answers":["Large"]}}}).as_object().unwrap().clone() });
        assert_eq!(asked["native"]["questions"][0]["id"], "language");
        assert!(respond_action(9, &request, &Decision::Answers { answers: vec!["English".into()] }).is_err());
    }
    #[test]
    fn a_permission_answer_never_rewrites_the_native_command_or_widens_it() {
        let request = asked(DecisionKind::Permission, json!({"provider":"codex","method":"item/commandExecution/requestApproval","native":{"command":"make test","approvalId":"approval-2"}}));
        let Action::Respond { decision, asked, .. } = respond_action(7, &request, &Decision::Allow).unwrap() else { panic!("expected response") };
        assert_eq!(decision, WireDecision::Allow { updated_input: serde_json::Map::new() });
        assert_eq!(asked["native"]["approvalId"], "approval-2");
        assert!(respond_action(7, &request, &Decision::Decline).is_err());
    }
    #[test]
    fn an_accepted_form_answers_with_the_values_the_user_filled_never_their_words() {
        let request = DecisionRequest::new("number:78".into(), None, DecisionKind::Elicitation, serde_json::to_vec(&json!({"provider":"codex",
            "method":"mcpServer/elicitation/request","native":{"requestedSchema":{"type":"object","properties":{"remember":{"type":"boolean"}}}}})).unwrap()).unwrap();
        let answered = |decision: Decision| match respond_action(3, &request, &decision).unwrap() {
            Action::Respond { decision, .. } => decision,
            other => panic!("{other:?}"),
        };
        assert_eq!(answered(Decision::Accept { text: "vale".into(), content: None }), WireDecision::Accept { content: Some(serde_json::Map::new()) });
        let filled = json!({"remember": true}).as_object().cloned();
        assert_eq!(answered(Decision::Accept { text: String::new(), content: filled.clone() }), WireDecision::Accept { content: filled });
    }
}
