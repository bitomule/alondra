// implements: finished-work
//! The search of finished work: what is asked of it and what it answers.
use alondra_domain_model::DomainError;
use serde::{Deserialize, Serialize};

pub use alondra_core::metrics::finished_work::{UseReport, Uses};

pub const MAX_QUERY_CHARS: usize = 200;
pub const DEFAULT_RESULTS: usize = 10;
pub const MAX_RESULTS: usize = 20;
pub const MAX_FRAGMENT_CHARS: usize = 300;
pub const MAX_PAGE_BYTES: usize = 12_000;

/// What a caller may reach, decided from its credential.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Reach {
    Everything,
    Project(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Search {
    pub words: String,
    pub reach: Reach,
    pub offset: usize,
    pub limit: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Opening {
    pub reference: String,
    pub reach: Reach,
    pub offset: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Request,
    Task,
    Delivery,
    Decision,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Named {
    pub id: String,
    pub title: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct PullRequest {
    pub name: String,
    pub state: String,
}

/// Where a result comes from, when it was and how its work ended.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Source {
    pub reference: String,
    pub kind: Kind,
    pub date: String,
    pub ended: String,
    pub project: Option<String>,
    pub task: Option<Named>,
    pub request: Named,
    pub pull_requests: Vec<PullRequest>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub answered_by: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Hit {
    #[serde(flatten)]
    pub source: Source,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub answer: Option<String>,
    pub fragment: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Found {
    pub total: usize,
    pub results: Vec<Hit>,
    pub next: Option<usize>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Part {
    pub name: String,
    pub text: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub by: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub date: Option<String>,
}

/// One page of a result: the texts of the parts of one name, joined page after page, are whole.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Opened {
    #[serde(flatten)]
    pub source: Source,
    pub shortened: bool,
    pub parts: Vec<Part>,
    pub next: Option<usize>,
}

pub trait FinishedWork: Send + Sync {
    fn search(&self, search: &Search) -> Result<Found, DomainError>;
    fn open(&self, opening: &Opening) -> Result<Opened, DomainError>;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reader {
    Orchestrator,
    Agent,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Use {
    Search { found: bool },
    Opening,
}
