//! The changes the user asks of the agent on an element of a waiting plan or final delivery. Each
//! is kept with the task, tied to its element, until the user sends them all together as the
//! card's request for changes or drops them by approving. A single list per task: the plan and
//! the delivery of a task never wait at the same time.
use serde::{Deserialize, Serialize};

/// The most changes one task holds at once.
pub const MAX_REQUESTED_CHANGES: usize = 100;
/// The most characters of one requested change.
pub const MAX_REQUESTED_CHANGE_CHARS: usize = 4_000;
/// The most characters of a passage of the card's text a change is about.
pub const PASSAGE_CHARS: usize = 200;

pub const PASSAGE_PREFIX: &str = "passage:";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RequestedChange {
    pub id: String,
    /// What it is about: `scenario:<spec>/<scenario>`, `spec:<spec>`, `component:<id>`,
    /// `machine:<component>/<machine>`, `decision:<id>`, `reference:<id>`, `summary`, or `passage:` and the first characters of a
    /// passage of the card's text.
    pub element: String,
    /// The element's title when the change was asked for, so it still reads once the element is gone.
    pub title: String,
    pub text: String,
    pub user_id: String,
    /// When it was asked for, in milliseconds since the Unix epoch.
    pub at: u64,
    /// A new proposal no longer holds its element.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub orphaned: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct RequestedChanges(pub Vec<RequestedChange>);

impl RequestedChanges {
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn iter(&self) -> impl Iterator<Item = &RequestedChange> {
        self.0.iter()
    }

    pub fn get(&self, id: &str) -> Option<&RequestedChange> {
        self.0.iter().find(|change| change.id == id)
    }

    /// The changes about `element`, in the order they were asked for.
    pub fn on<'a>(&'a self, element: &'a str) -> impl Iterator<Item = &'a RequestedChange> {
        self.0.iter().filter(move |change| change.element == element)
    }

    /// Marks each change whose spec, scenario, state machine or decision `holds` no longer says is there, and
    /// brings back one it says is there again. The other elements are never judged.
    pub fn mark_orphans(&mut self, holds: impl Fn(&str) -> bool) {
        for change in &mut self.0 {
            if ["scenario:", "spec:", "machine:", "decision:"].iter().any(|prefix| change.element.starts_with(prefix)) {
                change.orphaned = !holds(&change.element);
            }
        }
    }
}

impl RequestedChange {
    /// The passage a change on the card's own text is about.
    pub fn passage_element(text: &str) -> String {
        format!("{PASSAGE_PREFIX}{}", text.trim().chars().take(PASSAGE_CHARS).collect::<String>())
    }

    /// What the change says it is about, in English: «On the scenario “Title” (spec/id)».
    fn about(&self) -> String {
        let id = |prefix: &str| self.element.strip_prefix(prefix).unwrap_or_default().to_owned();
        let title = &self.title;
        match self.element.split_once(':').map_or(self.element.as_str(), |(kind, _)| kind) {
            "scenario" => format!("On the scenario “{title}” ({})", id("scenario:")),
            "spec" => format!("On the spec “{title}” ({})", id("spec:")),
            "decision" => format!("On the decision “{title}” ({})", id("decision:")),
            "machine" => format!("On the state machine “{title}” ({})", id("machine:")),
            "component" => format!("On the component “{title}”"),
            "reference" => format!("On the reference “{title}”"),
            "summary" => "On the summary".to_owned(),
            _ => format!("On “{title}”"),
        }
    }
}

/// The text the card's request for changes holds: one numbered line per change, with what it is about.
pub fn sent_text(changes: &[RequestedChange]) -> String {
    changes.iter().enumerate().map(|(n, change)| format!("{}. {}: {}", n + 1, change.about(), change.text.trim())).collect::<Vec<_>>().join("\n")
}
