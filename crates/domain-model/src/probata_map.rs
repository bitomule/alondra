// implements: task-flow
//! What Probata reads of the specs of a task, kept with it when they are proposed and when they
//! are delivered, so a card shows what was proposed or delivered without reading the worktree.
use crate::specs::SpecContent;
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProbataMap {
    /// Probata's views (`probata.views/0`) of the components the change touches, marked against
    /// the specs it is compared with.
    pub views: Value,
    /// Probata's graph rules of those components, with their states, tests and the files that
    /// implement them; only a delivery has them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub graph: Vec<Value>,
    /// The diagrams and mockups the scenarios list as assets, by path, as they were.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub assets: Vec<ProbataAsset>,
    /// Every spec file the change adds, changes or removes.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<ProbataFile>,
    /// The components the change does not touch, with their specs.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub rest: Vec<crate::specs::RestComponent>,
    /// The delivered commit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub commit: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProbataAsset {
    pub path: String,
    pub content: SpecContent,
}

/// A changed file: what it holds and what it held, each `None` when there was no such file.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProbataFile {
    pub path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub before: Option<String>,
}

impl ProbataMap {
    fn listed(&self, view: &str) -> impl Iterator<Item = &Value> {
        let wanted = view.to_owned();
        self.views["views"].as_array().into_iter().flatten().filter(move |found| found["view"] == wanted.as_str())
    }

    pub fn rules(&self) -> impl Iterator<Item = &Value> {
        self.listed("rule")
    }

    pub fn decisions(&self) -> impl Iterator<Item = &Value> {
        self.listed("decision")
    }

    /// Whether the map holds the element a requested change names: `spec:`, `scenario:` or
    /// `decision:` and its Probata reference. A removed element is not held, though it still has its node.
    pub fn holds(&self, element: &str) -> bool {
        let Some((kind, reference)) = element.split_once(':') else { return false };
        let mut found: Box<dyn Iterator<Item = &Value>> = match kind {
            "spec" => Box::new(self.rules().filter(|rule| rule["parent"].is_null())),
            "scenario" => Box::new(self.rules().filter(|rule| !rule["parent"].is_null())),
            "decision" => Box::new(self.decisions()),
            _ => return false,
        };
        found.any(|view| view["ref"] == reference && view["change"] != "removed")
            || kind == "spec" && self.rest.iter().flat_map(|component| &component.specs).any(|spec| spec.id == reference)
    }
}
