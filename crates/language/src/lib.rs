// implements: spec-help
//! The languages Alondra speaks. Its own crate, so what the apps carry needs nothing else of
//! Alondra.
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Lang {
    En,
    Es,
}
