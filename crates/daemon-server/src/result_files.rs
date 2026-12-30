// implements: delivery-card
//! A report or plan a node delivers outlives its session: the session's folders, its temporary
//! one included, go when the task closes, so the whole final result is kept in Alondra's files
//! folder and its card records where.
use alondra_domain_model::{Command, DeliveryTarget, DomainError};
use std::path::{Path, PathBuf};

const RESULTS: &str = "files/results";

/// Keeps the whole final result of a delivery without a pull request (its report, the files it
/// cites and its plan) and records the copy on its card. Returns the file it wrote, to remove if
/// the delivery is refused.
pub fn keep(home: &Path, command: &mut Command, implementers: Option<Vec<alondra_domain_model::OwnDecision>>) -> Result<Option<PathBuf>, DomainError> {
    let Command::PresentResult { task_id, interaction_id, body, targets, is_final: true, nothing_to_review: false, card, .. } = command else {
        return Ok(None);
    };
    card.kept_at = None;
    if targets.iter().any(|target| matches!(target, DeliveryTarget::PullRequest { .. })) {
        return Ok(None);
    }
    let file = home.join(RESULTS).join(segment(&task_id.0)).join(format!("{}.md", segment(&interaction_id.0)));
    if file.exists() {
        card.kept_at = Some(file.display().to_string());
        return Ok(None);
    }
    let report = card.content.as_ref().map(|content| content.body.trim()).filter(|text| !text.is_empty()).unwrap_or(body.trim());
    let opening = card.summary.as_ref().map(|summary| format!("{}\n\n", summary.opening(summary.language)));
    let decided = implementers.as_deref().or(card.own_decisions.as_deref()).filter(|list| !list.is_empty()).map(|list| {
        let lang = card.summary.as_ref().map(|summary| summary.language).or(card.language).unwrap_or(alondra_foundation::Lang::En);
        let entries: Vec<String> = list.iter().map(|decision| decision.markdown(lang)).collect();
        format!("## {}\n\n*{}*\n\n{}\n\n", alondra_domain_model::own_decisions::title(lang), alondra_domain_model::own_decisions::origin(lang), entries.join("\n\n"))
    });
    let mut text = format!("{}{}{report}\n", opening.unwrap_or_default(), decided.unwrap_or_default());
    if let Some(plan) = card.plan.as_deref().map(str::trim).filter(|plan| !plan.is_empty()) {
        text.push_str(&format!("\n---\n\n{plan}\n"));
    }
    let written = file.parent().map_or(Ok(()), std::fs::create_dir_all).and_then(|()| std::fs::write(&file, text));
    if let Err(error) = written {
        return Err(DomainError::new("storage_error", format!("could not keep the result in {}: {error}", file.display())));
    }
    card.kept_at = Some(file.display().to_string());
    Ok(Some(file))
}

/// An id as one safe file name: never a path that leaves its folder.
fn segment(id: &str) -> String {
    let name: String = id.chars().map(|c| if c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.') { c } else { '_' }).collect();
    if name.trim_matches('.').is_empty() { format!("_{name}") } else { name }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alondra_domain_model::{CardKind, CardSpec, ContentKind};

    fn delivery(targets: Vec<DeliveryTarget>, card: CardSpec) -> Command {
        Command::PresentResult {
            attachments: vec![], task_id: "t-research".into(), interaction_id: "result-1".into(), body: "Report".into(),
            targets, is_final: true, nothing_to_review: false, checklist: vec![], card,
        }
    }

    fn kept_at(command: &Command) -> Option<String> {
        let Command::PresentResult { card, .. } = command else { unreachable!() };
        card.kept_at.clone()
    }

    #[test]
    fn card_title_contract_keeps_reports_without_injecting_a_title() {
        let home = crate::test_support::Directory::new();
        let scratch = crate::test_support::Directory::new();
        std::fs::create_dir_all(&*scratch).unwrap();
        let cited = scratch.join("redraft-index.md");
        std::fs::write(&cited, "## Phases\n\n1. Index the library").unwrap();
        let body = format!("Full report below.\n\n## {}\n\n{}", cited.display(), std::fs::read_to_string(&cited).unwrap());
        let card = CardSpec::new(CardKind::Review, "Read the report on indexing the whole library")
            .content(ContentKind::Report, body)
            .plan("- [ ] Index the library in the background");
        let mut command = delivery(vec![DeliveryTarget::Text { text: "report".into() }], card);
        let written = keep(home.as_ref(), &mut command, None).unwrap().expect("a final report is kept");
        drop(scratch);
        assert!(!cited.exists(), "the temporary folder is gone");
        let kept = std::fs::read_to_string(&written).unwrap();
        assert!(written.starts_with(home.join("files/results/t-research")), "{}", written.display());
        assert!(kept.starts_with("Full report below."), "no title is injected into the content: {kept}");
        assert!(kept.contains("1. Index the library"), "the cited file's content survives: {kept}");
        assert!(kept.contains("- [ ] Index the library in the background"), "the plan survives: {kept}");
        assert_eq!(kept_at(&command), Some(written.display().to_string()), "the card records where it is kept");
    }

    #[test]
    fn a_pull_request_progress_or_silent_result_is_not_copied() {
        let home = crate::test_support::Directory::new();
        let card = || CardSpec::new(CardKind::Review, "Review the fix").content(ContentKind::Report, "Done");
        let mut pr = delivery(vec![DeliveryTarget::PullRequest { pr_id: "pr".into(), head: "a".repeat(40) }], card());
        assert_eq!(keep(home.as_ref(), &mut pr, None).unwrap(), None);
        let mut progress = delivery(vec![], card());
        if let Command::PresentResult { is_final, .. } = &mut progress { *is_final = false; }
        assert_eq!(keep(home.as_ref(), &mut progress, None).unwrap(), None);
        assert!(!home.join("files").exists(), "nothing written");
    }

    #[test]
    fn a_node_cannot_name_where_its_result_is_kept_or_write_outside_the_results_folder() {
        let home = crate::test_support::Directory::new();
        let mut card = CardSpec::new(CardKind::Review, "Read it").content(ContentKind::Report, "Report");
        card.kept_at = Some("/etc/passwd".into());
        let mut command = delivery(vec![], card);
        if let Command::PresentResult { task_id, interaction_id, .. } = &mut command {
            *task_id = "../../escape".into();
            *interaction_id = "..".into();
        }
        let written = keep(home.as_ref(), &mut command, None).unwrap().unwrap();
        assert!(written.starts_with(home.join("files/results")), "{}", written.display());
        assert_eq!(kept_at(&command), Some(written.display().to_string()));
    }

    // spec: spec-summaries/result/kept-report
    #[test]
    fn the_kept_report_starts_with_the_summary() {
        let home = crate::test_support::Directory::new();
        let mut card = CardSpec::new(CardKind::Review, "Read it").content(ContentKind::Report, "Detail of the work");
        card.summary = serde_json::from_value(serde_json::json!({
            "headline": "A search answers in half the time", "why": "It read every file twice", "technical": "The index is kept", "language": "en",
            "blocks": [{ "kind": "table", "columns": ["Files", "Time"], "rows": [["1,000", "2 s"]] }],
        })).unwrap();
        let mut command = delivery(vec![DeliveryTarget::Text { text: "report".into() }], card);
        let kept = std::fs::read_to_string(keep(home.as_ref(), &mut command, None).unwrap().unwrap()).unwrap();
        let at: Vec<usize> = ["A search answers in half the time", "| 1,000 | 2 s |", "It read every file twice", "The index is kept", "Detail of the work"]
            .iter().map(|part| kept.find(part).unwrap_or_else(|| panic!("{part}: {kept}"))).collect();
        assert!(at.is_sorted(), "{kept}");
    }

    // spec: delivery-card/own-decisions/kept-report
    #[test]
    fn the_kept_report_holds_the_list_between_the_summary_and_the_body() {
        let home = crate::test_support::Directory::new();
        let mut card = CardSpec::delivery("Detail of the work", &[], true);
        card.summary = Some(Box::new(alondra_domain_model::spec_summary::SpecSummary::plain("Refunds can be partial")));
        let said = vec![alondra_domain_model::OwnDecision { what: "Refunds round down".into(), why: "The plan did not say".into(), departs_from_plan: false, pr: None }];
        // A validator sends no list: the implementer's reaches the report from the rounds.
        card.own_decisions = None;
        let mut command = delivery(vec![DeliveryTarget::Text { text: "Done".into() }], card);

        let file = keep(home.as_ref(), &mut command, Some(said)).unwrap().expect("a kept report");

        let text = std::fs::read_to_string(file).unwrap();
        let at: Vec<usize> = ["Refunds can be partial", "## What the agent decided without asking you", "Refunds round down", "The plan did not say", "Detail of the work"]
            .iter().map(|part| text.rfind(part).unwrap_or_else(|| panic!("{part}: {text}"))).collect();
        assert!(at.windows(2).all(|pair| pair[0] < pair[1]), "{text}");
    }

    // spec: delivery-card/own-decisions/kept-report
    #[test]
    fn the_kept_report_holds_the_results_own_list_under_a_title_in_its_language() {
        let home = crate::test_support::Directory::new();
        let mut card = CardSpec::delivery("Detalle del trabajo", &[], true);
        let mut summary = alondra_domain_model::spec_summary::SpecSummary::plain("Los reembolsos pueden ser parciales");
        summary.language = alondra_foundation::Lang::Es;
        card.summary = Some(Box::new(summary));
        card.own_decisions = Some(vec![alondra_domain_model::OwnDecision { what: "Los reembolsos se redondean a la baja".into(), why: "El plan no lo decía".into(), departs_from_plan: false, pr: None }]);
        let mut command = delivery(vec![DeliveryTarget::Text { text: "Hecho".into() }], card);

        let file = keep(home.as_ref(), &mut command, None).unwrap().expect("a kept report");

        let text = std::fs::read_to_string(file).unwrap();
        let at: Vec<usize> = ["Los reembolsos pueden ser parciales", "## Lo que el agente decidió sin preguntarte", "Los reembolsos se redondean a la baja", "El plan no lo decía", "Detalle del trabajo"]
            .iter().map(|part| text.rfind(part).unwrap_or_else(|| panic!("{part}: {text}"))).collect();
        assert!(at.windows(2).all(|pair| pair[0] < pair[1]), "{text}");
    }
}
