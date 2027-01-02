// implements: kept-components
//! What Probata reads of the specs of a task, kept with it when they are proposed and when they
//! are delivered, so a card shows what was proposed or delivered without reading the worktree.
use crate::specs::SpecContent;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::{value::RawValue, Value};

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProbataMap {
    /// Probata's views (`probata.views/0`) of the components the change touches, marked against
    /// the specs it is compared with.
    pub views: Value,
    /// Probata's graph rules of those components, with their states, tests and the files that
    /// implement them; only a delivery has them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub graph: Vec<Value>,
    /// Probata's graph events of those components, each with its state and tests; only a delivery
    /// has them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub events: Vec<Value>,
    /// Probata's views of the components the change does not touch that depend on a touched one,
    /// that one depends on, or that share a boundary with one.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub links: Vec<Value>,
    /// What the change opens again in validation. None in a map kept before Alondra asked for it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub impact: Option<ProbataImpact>,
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
#[serde(rename_all = "snake_case")]
pub enum ProbataImpact {
    Reopens {
        /// The test files that run again.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        tests: Vec<String>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        judgments: Vec<ReopenedJudgment>,
    },
    /// Probata could not read the files of the project.
    Unread,
}

/// A judgment the change opens again, on the rule `title` names.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReopenedJudgment {
    #[serde(rename = "ref")]
    pub reference: String,
    pub title: String,
    pub asked: ReopenedCheck,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReopenedCheck {
    /// Whether the scenarios of a spec add up to what it says: Probata 0.13 stopped asking it. Kept
    /// so that maps stored before still read.
    Composition,
    Method {
        method: String,
        by_person: bool,
        /// The title of the rule a convention is judged on.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        on: Option<String>,
    },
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

/// A rule as Probata names it, from any form a citation takes: `<component>/<rule>`, the same with
/// the dot of a spec's identifier (`<component>.<rule>/<scenario>`), or with a check's method after it.
pub fn probata_name(cited: &str) -> String {
    let named = cited.split_once(" [").map_or(cited, |(named, _)| named);
    match named.split_once('/') {
        Some((spec, rest)) => format!("{}/{rest}", spec.replacen('.', "/", 1)),
        None => named.to_owned(),
    }
}

/// A map as the domain keeps it: its JSON text, which takes a fraction of the memory of its tree
/// of values, read only to draw it. It saves and loads as the map itself.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeptMap(Box<str>);

impl KeptMap {
    pub fn read(&self) -> ProbataMap {
        serde_json::from_str(&self.0).expect("the text was written from a map")
    }
}

impl From<ProbataMap> for KeptMap {
    fn from(map: ProbataMap) -> Self {
        Self(serde_json::to_string(&map).expect("a map is JSON").into_boxed_str())
    }
}

impl Serialize for KeptMap {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serde_json::from_str::<&RawValue>(&self.0).map_err(serde::ser::Error::custom)?.serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for KeptMap {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        ProbataMap::deserialize(deserializer).map(Self::from)
    }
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

    /// The reference of each rule it reads, and whether the change removes it.
    pub fn rule_names(&self) -> impl Iterator<Item = (&str, bool)> {
        self.rules().filter_map(|rule| Some((rule["ref"].as_str()?, rule["change"] == "removed")))
    }

    pub fn machines(&self) -> impl Iterator<Item = &Value> {
        self.listed("state-machine")
    }

    /// Whether the map holds the element a requested change names: `spec:`, `scenario:`, `machine:`
    /// or `decision:` and its Probata reference. A removed element is not held, though it still has its node.
    pub fn holds(&self, element: &str) -> bool {
        let Some((kind, reference)) = element.split_once(':') else { return false };
        let mut found: Box<dyn Iterator<Item = &Value>> = match kind {
            "spec" => Box::new(self.rules().filter(|rule| rule["parent"].is_null())),
            "scenario" => Box::new(self.rules().filter(|rule| !rule["parent"].is_null())),
            "decision" => Box::new(self.decisions()),
            "machine" => Box::new(self.machines()),
            _ => return false,
        };
        found.any(|view| view["ref"] == reference && view["change"] != "removed")
            || kind == "spec" && self.rest.iter().flat_map(|component| &component.specs).any(|spec| spec.id == reference)
    }
}
