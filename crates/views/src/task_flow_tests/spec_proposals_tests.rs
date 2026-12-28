use super::*;

// spec: spec-proposals/probata-proposals/the-card-shows-the-text [unit]
#[test]
fn the_specs_of_a_probata_plan_show_what_each_file_changes_and_no_way_to_edit_it() {
    let mut state = fixture();
    super::super::tests::hold_plan(&mut state);
    if let InteractionPayload::Question { options, .. } = &mut state.interactions.get_mut(&"i-1".into()).unwrap().payload { *options = Hold::Plan.options_offering(false); }
    let (methods, before) = ("[method.unit]\nrunner = \"a\"\nshard = 1\nkeep = 2\nkeep = 3\n\n[method.review]\njudge = \"agent\"\n", "[method.unit]\nrunner = \"a\"\nshard = 1\nkeep = 2\nkeep = 3\n");
    let dirs = SpecDirs { specs: "specs".into(), decisions: None, reference: None, probata: true };
    let check = SpecCheck { mode: SpecMode::Committed, before: [(BILLING_PATH.to_owned(), None), (METHODS_PATH.to_owned(), Some(before.into()))].into(), dirs, ..SpecCheck::default() };
    state.tasks.get_mut(&"t-1".into()).unwrap().specs.draft = Some(SpecDraft { level: SpecLevel::Light,
        files: [(BILLING_PATH.to_owned(), Some(BILLING.into())), (METHODS_PATH.to_owned(), Some(methods.into()))].into(), check, revision: 7, edited: false, summary: None });
    for (lang, edit, approve, changes) in [(Lang::En, "Edit the specs", "Approve", "Request changes"), (Lang::Es, "Editar las specs", "Aprobar", "Pedir cambios")] {
        let view = render(&state, &LiveSnapshot::default(), Client::Tui, lang, "card:i-1", "");
        let whole = serde_json::to_string(&view).unwrap();
        assert!(!whole.contains(edit), "no button edits a spec: {whole}");
        let opened = render(&state, &LiveSnapshot::default(), Client::Tui, lang, "task_specs:t-1", "");
        let specs = shown(&opened, "specs");
        assert!(specs.contains(BILLING.trim_end()), "the new file is whole, {lang:?}: {specs}");
        assert!(specs.contains("⋯\n shard = 1\n keep = 2\n keep = 3\n+\n+[method.review]\n+judge = \"agent\""), "{lang:?}: {specs}");
        assert!(!specs.contains("runner"), "lines far from a change are left out, {lang:?}: {specs}");
        assert!(opened.sections.iter().filter(|section| section.id == "specs").flat_map(|section| &section.items).all(|item| !matches!(item, Item::Actions(_) | Item::SpecSheet(_))), "its files are only read: {opened:?}");
        assert!(whole.contains(approve) && whole.contains(changes), "{whole}");
    }
}
