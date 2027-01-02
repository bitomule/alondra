//! What a Test card says apart from its why: where to try it, what to do and what to answer.
// implements: card-reading
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TestParts {
    #[serde(rename = "where")]
    pub place: String,
    pub steps: Vec<String>,
    pub works: String,
    pub fails: String,
}

impl TestParts {
    pub const PLACE_MAX: usize = 120;
    pub const STEPS_MAX: usize = 10;
    pub const STEP_MAX: usize = 300;
    pub const ANSWER_MAX: usize = 200;

    /// The steps without the numbers or bullets their author wrote: whoever shows them numbers them.
    pub fn bare_steps(&self) -> impl Iterator<Item = &str> {
        self.steps.iter().enumerate().map(|(at, step)| without_number(step.trim(), at + 1))
    }

    /// The first part that is missing or does not fit, and what to send instead.
    pub fn problem(&self) -> Option<(&'static str, String)> {
        let line = |field: &'static str, text: &str, max: usize| {
            let text = text.trim();
            (text.is_empty() || text.chars().count() > max || text.contains(['\n', '\r']))
                .then(|| (field, format!("send it in one line of at most {max} characters; it is never cut")))
        };
        if let Some(problem) = line("where", &self.place, Self::PLACE_MAX) {
            return Some(problem);
        }
        let steps: Vec<&str> = self.bare_steps().collect();
        if steps.is_empty() || steps.len() > Self::STEPS_MAX {
            return Some(("steps", format!("send from 1 to {} steps, one string each; none is dropped", Self::STEPS_MAX)));
        }
        if steps.iter().any(|step| step.is_empty() || step.chars().count() > Self::STEP_MAX || step.contains(['\n', '\r'])) {
            return Some(("steps", format!("send one line a step, at most {} characters a step; none is cut", Self::STEP_MAX)));
        }
        line("works", &self.works, Self::ANSWER_MAX).or_else(|| line("fails", &self.fails, Self::ANSWER_MAX))
    }
}

fn without_number(step: &str, number: usize) -> &str {
    let numbered = step.strip_prefix(&number.to_string()).and_then(|rest| rest.strip_prefix(['.', ')']));
    let bulleted = || step.strip_prefix(['-', '*', '•']);
    match numbered.or_else(bulleted) {
        Some(rest) if rest.starts_with(' ') => rest.trim_start(),
        _ => step,
    }
}
