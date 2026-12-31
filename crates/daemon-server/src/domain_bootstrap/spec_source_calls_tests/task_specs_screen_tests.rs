use super::*;

// spec: task-specs-screen/large-maps/too-large-goes-on-in-parts
#[tokio::test]
async fn a_change_whose_map_does_not_fit_even_shortened_is_proposed() {
    let (fixture, _) = working(too_large()).await;
    call(&fixture, proposing(vec![sourced(SPEC, DRAFT)])).unwrap();
    approve(&fixture);
    let written = task(&fixture).specs.due().iter().map(|(path, text)| (path.clone(), specs::fingerprint(text.as_ref()))).collect();
    execute(&fixture, Actor::System, Command::RecordSpecsWritten { task_id: TASK.into(), written });
    execute(&fixture, Actor::Agent { agent_id: "agent-a".into() }, Command::RequestSpecChange { task_id: TASK.into(), reason: "Refunds give back 30 EUR".into() });
    call(&fixture, amending(vec![sourced(SPEC, DRAFT)])).unwrap();
    assert_eq!(task(&fixture).specs.amendments.len(), 1);
}

/// A move of 757 rules from another engine: 510 that only say another way how they are verified,
/// 55 that are new and the rest unchanged.
fn engine_change() -> Value {
    let step = "a task with a pull request that waits for its checks, ".repeat(6);
    let rules = (0..757).map(|n| {
        let change = match n { 0..510 => "changed", 510..565 => "new", _ => "unchanged" };
        let mut rule = json!({ "view": "rule", "ref": format!("billing/refunds/case-{n:04}"), "id": format!("case-{n:04}"),
            "component": "billing", "title": format!("What the person sees when case {n} happens to the task"), "parent": "billing/refunds",
            "rests_on": [], "background": [], "given": [{ "text": step }], "examples": null, "properties": { "when": step, "then": step, "verify": ["unit"] },
            "change": change, "source": { "file": SPEC } });
        if change == "changed" {
            rule["was"] = json!({ "properties": { "given": step, "when": step, "then": step, "verify": ["bazel"] } });
        }
        rule
    });
    let subject = json!({ "view": "rule", "ref": "billing/refunds", "id": "refunds", "component": "billing", "title": "Refunds", "parent": null,
        "rests_on": [], "background": [], "given": [], "examples": null, "properties": {}, "change": "unchanged", "source": { "file": SPEC } });
    json!({ "schema": "probata.views/0", "components": [{ "id": "billing", "depends": [], "change": "changed" }],
        "views": std::iter::once(subject).chain(rules).collect::<Vec<_>>(),
        "against": { "counts": { "rules": { "new": 55, "changed": 510, "moved": 0, "renamed": 0, "removed": 0, "unchanged": 193 }, "decisions": { "new": 0, "changed": 0, "removed": 0 } } } })
}

// spec: task-specs-screen/large-maps/only-the-way-it-is-checked
#[tokio::test]
async fn a_move_of_the_specs_to_another_engine_is_proposed_whole() {
    let (fixture, _) = working(engine_change()).await;
    call(&fixture, proposing(vec![sourced(SPEC, DRAFT)])).unwrap();
    assert!(task(&fixture).specs.draft.is_some());
}

// spec: task-specs-screen/edits-on-the-map/apply-refused-with-errors
#[tokio::test]
async fn an_edit_with_errors_is_refused_in_the_language_of_the_user() {
    let (fixture, root) = working(json!({})).await;
    call(&fixture, proposing(vec![sourced(SPEC, DRAFT)])).unwrap();
    hold_the_plan(&fixture);
    let mut save = Command::SaveSpecEdit { task_id: TASK.into(), expected: None, at: 1, reading: Default::default(),
        files: vec![SavedSpecFile { path: SPEC.into(), text: CHANGED.replace("    Then the customer receives 20 EUR\n", ""), from: None, removed: false }] };
    crate::spec_checks::stamp(&*fixture.domain, &mut save).unwrap();
    execute(&fixture, Actor::User { user_id: "fixture-user".into() }, save);
    write(&root, BROKEN, b"");
    let before = task(&fixture).specs;
    for (lang, said) in [
        ("es", "Tu edición no se puede aplicar: Probata no puede leerla\nspecs/billing/billing.feature:4: a la regla `billing/refund-what-is-left` le falta un `then`"),
        ("en", "Your edit cannot be applied: Probata cannot read it\nspecs/billing/billing.feature:4: rule `billing/refund-what-is-left` needs a `then`"),
    ] {
        let state = fixture.domain.state().unwrap();
        let action = format!("spec_text:{TASK}@{}~apply", before.edit.as_ref().unwrap().version);
        let request: crate::views::actions::ActionRequest = serde_json::from_value(json!({ "protocol": alondra_view_model::VIEWS_PROTOCOL, "command_id": format!("apply-{lang}"),
            "data_epoch": state.data_epoch, "client": "tui", "lang": lang, "action_id": action })).unwrap();
        let action = alondra_view_model::action_id::ActionId::parse(&request.action_id).unwrap();
        let lang = if lang == "es" { alondra_core::text::Lang::Es } else { alondra_core::text::Lang::En };
        let refused = crate::views::spec_actions::edit(&*fixture.domain, &state, &action, &request, "fixture-user", lang, &|| Ok(())).unwrap();
        assert_eq!((refused["outcome"].as_str(), refused["code"].as_str(), refused["message"].as_str()), (Some("rejected"), Some("specs_unreadable"), Some(said)));
        assert_eq!(task(&fixture).specs, before);
    }
}
