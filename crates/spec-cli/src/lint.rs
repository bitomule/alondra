// implements: spec-cli
use std::io::Write;

use alondra_spec_engine::{Files, Finding, LintLimits, Project, Rule};
use anyhow::Result;

use crate::replay::quoted;

pub(crate) fn lint(project: &Project, files: &dyn Files, limits: &LintLimits, json: bool, out: &mut dyn Write) -> Result<bool> {
    let findings = project.lint(files, limits);
    match json {
        true => writeln!(out, "{}", findings_json(&findings, limits))?,
        false => {
            for finding in &findings {
                writeln!(out, "{}:{}: {}: {}: {}", finding.path, finding.line, finding.rule.as_str(), finding.subject, finding.message)?;
            }
            let count = findings.len();
            writeln!(out, "{}", trf!("{count} warnings", "{count} avisos"))?;
        }
    }
    Ok(findings.iter().any(|finding| finding.rule == Rule::LineReference))
}

fn findings_json(findings: &[Finding], limits: &LintLimits) -> String {
    let listed: Vec<String> = findings
        .iter()
        .map(|finding| {
            format!(
                "    {{\"rule\": {}, \"path\": {}, \"line\": {}, \"subject\": {}, \"message\": {}}}",
                quoted(finding.rule.as_str()),
                quoted(&finding.path),
                finding.line,
                quoted(&finding.subject),
                quoted(&finding.message)
            )
        })
        .collect();
    let body = match listed.is_empty() {
        true => "[]".to_owned(),
        false => format!("[\n{}\n  ]", listed.join(",\n")),
    };
    format!(
        "{{\n  \"limits\": {{\"owned_files\": {}, \"document_lines\": {}, \"shared_inputs\": {}}},\n  \"findings\": {body}\n}}",
        limits.owned_files, limits.document_lines, limits.shared_inputs
    )
}
