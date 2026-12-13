use super::*;
pub use alondra_store_sqlite::metrics_fold::*;
pub(super) use alondra_store_sqlite::testing::{DAY_MS, samples_of_folded_tasks, idle_sessions_without_task, tasks_into_weeks};
use alondra_core::Millis;
use alondra_core::metrics::steps::StepCounts;
use alondra_core::metrics::{Role, Usage};
use rusqlite::{Transaction, params};

#[path = "metrics_fold_tests.rs"]
pub mod tests;
