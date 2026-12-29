// implements: task-specs-screen
//! The specs of a task as one map every client draws: a summary, the components the specs touch,
//! each spec with its scenarios, then the decisions and the reference prose. The daemon decides
//! every count, word, mark, state, order and action; a client only draws the map and moves
//! through it, never asking the daemon for a node it already holds.
use super::{Action, Icon, Link, SheetChange, SheetLaneKind, SheetLine, SheetPart, SheetResult, Tone};
use serde::{Deserialize, Serialize};

/// How a node changed against what the project had: a symbol and a word, never only a colour.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MapMark {
    pub change: SheetChange,
    /// «+», «~», «−» or «·».
    pub symbol: String,
    /// «new», «changed», «removed» or «unchanged», in the reader's language.
    pub word: String,
}

impl MapMark {
    pub fn of(change: SheetChange, word: impl Into<String>) -> Self {
        let symbol = match change {
            SheetChange::New => "+",
            SheetChange::Changed => "~",
            SheetChange::Removed => "−",
            SheetChange::Unchanged => "·",
        };
        Self { change, symbol: symbol.into(), word: word.into() }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SpecMap {
    /// Where the specs stand: «Plan waiting for approval · Light».
    pub stage: String,
    /// What the specs change, in one line.
    pub summary: String,
    /// Every node, in the order a tree lists them; a node comes after its parent.
    pub nodes: Vec<MapNode>,
    /// The node the map opens on.
    pub selected: String,
    /// What the whole map allows: ask for a change on any element, and send the ones waiting.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub actions: Vec<Action>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MapKind {
    Summary,
    Group,
    Component,
    Spec,
    Scenario,
    /// A state machine of a component Probata reads.
    Machine,
    Decision,
    Reference,
    /// A changed spec file read whole.
    File,
    #[serde(other)]
    Other,
}

/// The most bytes of the map of a change of specs a screen is given whole.
pub const MAP_BYTES: usize = 700 * 1024;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MapNode {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<String>,
    pub kind: MapKind,
    pub title: String,
    /// How it changed: a mark and a word, never only a colour.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mark: Option<MapMark>,
    /// «2 of 4 specs», «3 scenarios».
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    /// How a delivery validated it, or how many of its scenarios are in each state.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub state: Option<SheetLine>,
    /// Drawn open until the reader closes it.
    #[serde(default)]
    pub open: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub blocks: Vec<MapBlock>,
    /// What the node allows, each with its key.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub actions: Vec<Action>,
    /// The unified diff of a changed spec's file.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub diff: Option<MapDiff>,
    /// Where the editor opens for a node of a large map that does not repeat the commands the map
    /// holds once. Read it with `SpecMap::place`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shortened: Option<MapPlace>,
}

/// What stands for the selected node in the commands a large map holds once: as the node a
/// command is on, and as its title in a question.
pub const SHORTENED_TARGET: &str = "shortened";
pub const SHORTENED_TITLE: &str = "{title}";

impl MapKind {
    /// What `op`, a command a large map holds once, adds to a node of this kind: empty when it adds
    /// nothing, and `None` when the node does not admit it.
    pub fn admits(self, op: &str) -> Option<&'static [&'static str]> {
        match (self, op) {
            (Self::Spec, "add") => Some(&["scenario"]),
            (Self::Component, "add") => Some(&["spec", "decision"]),
            (Self::Scenario | Self::Spec | Self::Component, "rename" | "out") | (Self::Decision, "replace") => Some(&[]),
            _ => None,
        }
    }
}

/// Travels as `[path, line]`: a large map holds more than a thousand. An empty path is the file of
/// the node above, and the line 0 a file nobody read.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "(String, u32)", into = "(String, u32)")]
pub struct MapPlace {
    pub path: String,
    pub line: u32,
}

impl From<(String, u32)> for MapPlace {
    fn from((path, line): (String, u32)) -> Self {
        Self { path, line }
    }
}

impl From<MapPlace> for (String, u32) {
    fn from(place: MapPlace) -> Self {
        (place.path, place.line)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MapDiffKind {
    Added,
    Removed,
    Context,
    /// Unchanged lines left out between two changes.
    Gap,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MapDiffLine {
    pub kind: MapDiffKind,
    /// «+», «−», a space or «⋯», so a change never reads by colour alone.
    pub symbol: String,
    pub text: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MapDiff {
    pub label: String,
    pub lines: Vec<MapDiffLine>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MapFact {
    pub label: String,
    pub value: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mark: Option<MapMark>,
    /// The node it leads to.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub node: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MapLine {
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mark: Option<MapMark>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub state: Option<SheetLine>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub node: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MapStep {
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mark: Option<MapMark>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub table: Vec<Vec<String>>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MapLane {
    pub kind: SheetLaneKind,
    pub label: String,
    pub steps: Vec<MapStep>,
    /// What the lane held before, when the change altered it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub before: Option<MapBefore>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MapBefore {
    /// «Before» and «Now», which head the old steps and the ones of the lane.
    pub label: String,
    pub now: String,
    pub steps: Vec<MapStep>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum MapBlock {
    Notice { text: String, tone: Tone, #[serde(default, skip_serializing_if = "Option::is_none")] link: Option<Link> },
    Facts { items: Vec<MapFact> },
    /// Markdown a person reads as text.
    Text { text: String, #[serde(default, skip_serializing_if = "Option::is_none")] mark: Option<MapMark> },
    /// A Mermaid diagram as its text.
    Diagram {
        title: String,
        code: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        mark: Option<MapMark>,
        /// Where a diagram Alondra generates comes from: «Generated from the specs».
        #[serde(default, skip_serializing_if = "Option::is_none")]
        origin: Option<String>,
        /// Every box and arrow of a generated diagram as lines, read where it cannot be drawn.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        list: Vec<String>,
    },
    Mockup { part: SheetPart },
    Lines { #[serde(default, skip_serializing_if = "Option::is_none")] label: Option<String>, lines: Vec<MapLine> },
    Steps { lanes: Vec<MapLane> },
    /// A table, its first row the columns.
    Table { label: String, rows: Vec<Vec<String>> },
    Result { result: SheetResult },
    /// A change the user asked of the agent on this node, waiting to be sent.
    Requested { label: String, text: String, #[serde(default, skip_serializing_if = "Option::is_none")] about: Option<String>, #[serde(default, skip_serializing_if = "std::ops::Not::not")] orphaned: bool, #[serde(default, skip_serializing_if = "Vec::is_empty")] actions: Vec<Action> },
    #[serde(other)]
    Unknown,
}

impl MapNode {
    pub fn state_icon(&self) -> Option<Icon> {
        self.state.as_ref().map(|state| state.icon)
    }
}

impl SpecMap {
    pub fn node(&self, id: &str) -> Option<&MapNode> {
        self.nodes.iter().find(|node| node.id == id)
    }

    /// Where the editor opens for `node`, one that does not repeat the commands of the map.
    pub fn place(&self, node: &MapNode) -> Option<MapPlace> {
        let place = node.shortened.as_ref().filter(|place| place.line > 0)?;
        if !place.path.is_empty() {
            return Some(place.clone());
        }
        let above = self.place(self.node(node.parent.as_deref()?)?)?;
        Some(MapPlace { path: above.path, line: place.line })
    }
}
