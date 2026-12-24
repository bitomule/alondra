//! What the repository's own check of its specs fails on: only what an implementer can fix before a
//! validator starts. Specs or a ledger that do not load, a ledger file of nothing, a suite without a
//! pass at its current fingerprint, a scenario no test declares, a judgment recorded unmet, and a
//! document a validation reads that cites a line of a file. A
//! judgment not recorded yet does not fail it: only a validator records judgments, and a delivery
//! is refused without them.
use alondra_spec_engine::{Files, Kind, LintLimits, Rule, State, load};

fn skipped(component: &str, subject: &str, skip: &[&str]) -> bool {
    let named = subject.split(['.', '/']).next().unwrap_or_default();
    skip.contains(&component) || skip.contains(&named)
}

fn fails(kind: Kind, state: State) -> bool {
    match kind {
        Kind::Suite | Kind::Passes => state != State::Valid,
        Kind::Adequate | Kind::Judged | Kind::Reference => matches!(state, State::Unmet | State::Failed | State::Uncovered),
    }
}

/// Why the specs `files` hold fail the check, one line each, leaving out the components in `skip`;
/// empty when the check passes.
pub fn failures(files: &dyn Files, skip: &[&str]) -> Vec<String> {
    let project = match load(files) {
        Ok(project) => project,
        Err(problems) => {
            return problems.iter().map(|problem| format!("the specs do not load: {} {}: {}", problem.code.as_str(), problem.path, problem.message)).collect();
        }
    };
    let report = project.report(None);
    let mut failures: Vec<String> = report
        .items
        .iter()
        .filter(|item| fails(item.kind, item.state) && !skipped(&item.component, &item.subject, skip))
        .map(|item| format!("{} {} {}", item.state.as_str(), item.kind.as_str(), item.subject))
        .collect();
    failures.extend(report.leftover.iter().map(|path| format!("a ledger file of nothing: {path}")));
    failures.extend(
        project
            .lint(files, &LintLimits::default())
            .iter()
            .filter(|finding| finding.rule == Rule::LineReference)
            .map(|finding| format!("a line citation: {}:{}: {}", finding.path, finding.line, finding.subject)),
    );
    failures
}
