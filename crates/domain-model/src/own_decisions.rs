// implements: delivery-card/own-decisions
//! What the agent that built some work says it decided without asking the user. Alondra checks the
//! shape and the limits of the list and never reads its words.
use crate::PrId;
use alondra_core::text::{t, Lang};
use serde::{Deserialize, Serialize};

pub const ENTRIES_MAX: usize = 10;
pub const WHAT_MAX: usize = 160;
pub const WHY_MAX: usize = 300;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct OwnDecision {
    pub what: String,
    pub why: String,
    #[serde(default)]
    pub departs_from_plan: bool,
    /// The pull request it was said of. Only Alondra sets it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pr: Option<PrId>,
}

/// Where a list leaves its limits: the field, as the author named it, and what is wrong.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OwnDecisionsProblem {
    pub field: String,
    pub message: String,
}

pub fn check(list: &[OwnDecision]) -> Result<(), OwnDecisionsProblem> {
    let problem = |field: String, message: String| Err(OwnDecisionsProblem { field, message });
    if list.len() > ENTRIES_MAX {
        return problem("own_decisions".into(), format!("The list has at most {ENTRIES_MAX} entries: keep the ones the user would see or use differently"));
    }
    list.iter().enumerate().try_for_each(|(index, decision)| {
        let what = decision.what.trim();
        if what.is_empty() || what.chars().count() > WHAT_MAX || what.contains(['\n', '\r']) {
            return problem(format!("own_decisions[{index}].what"), format!("What was decided is one non-empty line of at most {WHAT_MAX} characters"));
        }
        let why = decision.why.trim();
        if why.is_empty() || why.chars().count() > WHY_MAX {
            return problem(format!("own_decisions[{index}].why"), format!("The why has from 1 to {WHY_MAX} characters"));
        }
        Ok(())
    })
}

pub fn title(lang: Lang) -> &'static str {
    t!(lang, "What the agent decided without asking you", "Lo que el agente decidió sin preguntarte")
}

/// The line that says whose words the list holds.
pub fn origin(lang: Lang) -> &'static str {
    t!(lang, "The agent says so; Alondra has not checked it", "Lo dice el agente; Alondra no lo ha comprobado")
}

impl OwnDecision {
    /// One decision with its reason, as Markdown.
    pub fn markdown(&self, lang: Lang) -> String {
        let departs = if self.departs_from_plan { t!(lang, "Departs from the plan: ", "Se aparta del plan: ") } else { "" };
        format!("{departs}**{}**\n\n{}", self.what.trim(), self.why.trim())
    }
}
