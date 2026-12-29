use super::*;

// spec: spec-summaries/result/image-kept [unit]
#[tokio::test]
async fn alondra_keeps_the_image_of_a_results_summary() {
    let (fixture, root) = working(json!({})).await;
    write(&root, "shots/after.png", &png());
    let mut summary = SpecSummary::plain("A search answers in half the time");
    summary.blocks = serde_json::from_value(json!([{"kind":"image", "source":"shots/after.png", "alt":"The search after"}])).unwrap();
    let mut card = CardSpec::delivery("Detail of the work", &[], true);
    card.summary = Some(Box::new(summary));
    let command = serde_json::from_value(json!({"kind":"present_result", "task_id":TASK, "interaction_id":"sources-result",
        "body":"Detail of the work", "is_final":true, "targets":[{"kind":"text", "text":"Done"}], "card":card})).unwrap();
    call(&fixture, command).unwrap();
    std::fs::remove_file(root.join("shots/after.png")).unwrap();

    let summary = fixture.domain.state().unwrap().interactions[&"sources-result".into()].card.summary.clone().unwrap();
    let alondra_domain_model::spec_summary::SummaryBlock::Image { image: Some(copy), .. } = &summary.blocks[0] else { panic!("{summary:?}") };
    assert!(summary.opening(summary.language).contains(&format!("![The search after]({})", copy.route())));
    use alondra_domain_model::specs::KeptImages as _;
    assert!(alondra_engine_ports::kept_images::HomeImages::new(&fixture.home).read(copy).is_some(), "the copy outlives the file");
}

// spec: spec-summaries/spec-view/from-the-worktree [unit]
#[tokio::test]
async fn a_draft_of_many_files_is_read_from_the_worktree() {
    let (fixture, root) = working(json!({})).await;
    let text = |n: usize| format!("Feature: Subject {n}\n");
    for n in 0..158 {
        write(&root, &format!(".scratch/{n}.feature"), text(n).as_bytes());
    }
    let view = |files: Vec<SpecFile>| crate::spec_views::read(&*fixture.domain, &fixture.agent, crate::spec_views::SpecViewQuery { task_id: TASK.into(), files, reference: None });
    let path = |n: usize| format!("specs/billing/subject-{n}.feature");
    let by_source = view((0..158).map(|n| sourced(&path(n), &format!(".scratch/{n}.feature"))).collect()).unwrap();
    let by_text = view((0..158).map(|n| SpecFile::of(path(n), Some(text(n).as_str().into()))).collect()).unwrap();
    assert_eq!(by_source, by_text);
    let mut missing: Vec<SpecFile> = (0..3).map(|n| sourced(&path(n), &format!(".scratch/{n}.feature"))).collect();
    missing[2].source = Some(".scratch/none.feature".into());
    assert_eq!(view(missing).unwrap_err().subject.as_deref(), Some("files[2].source"));
}
