use super::*;

// spec: task-specs-screen/large-maps/too-large-is-refused [unit]
#[tokio::test]
async fn a_change_whose_map_cannot_fit_is_refused_when_it_is_proposed() {
    for command in [proposing as fn(Vec<SpecFile>) -> Command, amending] {
        let (fixture, _) = working(too_large()).await;
        let before = fixture.domain.state().unwrap();
        let refused = call(&fixture, command(vec![sourced(SPEC, DRAFT)])).unwrap_err();
        assert_eq!(refused.code, "specs_too_large");
        let size = refused.message.split_once("takes ").and_then(|(_, rest)| rest.split_once(" KB")).and_then(|(size, _)| size.parse::<usize>().ok());
        assert!(size.is_some_and(|size| size > 700), "the size of the map: {}", refused.message);
        assert!(refused.message.contains("limit is 700 KB") && refused.message.contains("in parts"), "{}", refused.message);
        assert_eq!(fixture.domain.state().unwrap().revision, before.revision, "nothing is held and no card is raised");
    }
}

// spec: task-specs-screen/edits-on-the-map/apply-refused-with-errors [unit]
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
