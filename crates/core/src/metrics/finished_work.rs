// implements: finished-work/usage
//! How much the search of finished work was used, as `alondra metrics search` reads it.
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Uses {
    pub searches: u64,
    /// The searches that found something.
    pub found: u64,
    pub opened: u64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct UseReport {
    pub orchestrator: Uses,
    pub agents: Uses,
}
