//! What spec-driven work cost and what it came to, one record per ended task, and the comparisons
//! of `alondra metrics specs`. The record is facts only: what Alondra did not store is empty.
use super::report::{Period, Tokens};
use crate::Millis;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// The fewest tasks a group needs before its figures can be compared.
pub const ENOUGH_TASKS: usize = 20;
const MINUTE_MS: i64 = 60_000;
const DAY_MS: i64 = 24 * 60 * 60 * 1_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SpecsLevel {
    NoSpecs,
    None,
    Light,
    Full,
}

impl SpecsLevel {
    pub const ALL: [SpecsLevel; 4] = [Self::NoSpecs, Self::None, Self::Light, Self::Full];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::NoSpecs => "no_specs",
            Self::None => "none",
            Self::Light => "light",
            Self::Full => "full",
        }
    }

    pub fn approved(self) -> bool {
        matches!(self, Self::Light | Self::Full)
    }
}

/// What a model spent, in the dollars the provider reported.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModelCost {
    pub model: String,
    #[serde(rename = "cost_usd", with = "dollars")]
    pub cost_micros: Option<i64>,
}

/// One role of a task: who ran it and what it spent. A task without stages has the one role
/// `single`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct StageEntry {
    pub role: String,
    /// `mixed` when the role ran on more than one model; then `models` lists them.
    pub model: Option<String>,
    pub effort: Option<String>,
    pub provider: Option<String>,
    pub runs: i64,
    pub tokens: Option<Tokens>,
    #[serde(rename = "cost_usd", with = "dollars")]
    pub cost_micros: Option<i64>,
    pub models: Vec<ModelCost>,
}

impl StageEntry {
    pub const MIXED: &'static str = "mixed";
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SddRecord {
    pub task_id: String,
    pub outcome: String,
    pub specs: SpecsLevel,
    pub staged: bool,
    pub created_at: Millis,
    pub first_delivery_at: Option<Millis>,
    pub done_at: Millis,
    pub minutes_to_delivery: Option<i64>,
    pub minutes_to_done: i64,
    pub validation_rounds: i64,
    pub unmet_before_delivery: i64,
    pub amendments_requested: i64,
    pub amendments_approved: i64,
    pub delivery_rejections: i64,
    pub reviewer_changes: i64,
    pub reopened: i64,
    /// The later tasks marked as fixing this one.
    pub fixes: i64,
    #[serde(rename = "cost_usd", with = "dollars")]
    pub cost_micros: Option<i64>,
    pub cost_by_model: Vec<ModelCost>,
    pub stages: Vec<StageEntry>,
    /// The side of the implementer trial the task was in, when it was in it.
    pub trial_arm: Option<String>,
}

impl SddRecord {
    pub fn minutes_between(from: Millis, to: Millis) -> i64 {
        (to - from).max(0) / MINUTE_MS
    }

    /// Whether the task needed more work after it was delivered: it was reopened or fixed later.
    pub fn reworked(&self) -> bool {
        self.reopened > 0 || self.fixes > 0
    }

    pub fn clean(&self) -> bool {
        !self.reworked() && self.delivery_rejections == 0 && self.reviewer_changes == 0
    }

    /// The model of the role that implemented it.
    pub fn implementer_model(&self) -> Option<&str> {
        let stage = self.stages.iter().find(|stage| stage.role == "implementer").or_else(|| self.stages.iter().find(|stage| stage.role == "single"))?;
        Some(stage.model.as_deref().unwrap_or("unknown"))
    }
}

/// The same figures for every group of tasks.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Group {
    pub group: String,
    pub tasks: usize,
    pub enough: bool,
    pub cost_usd_median: Option<f64>,
    pub cost_usd_average: Option<f64>,
    pub tasks_with_cost: usize,
    pub minutes_to_delivery_median: Option<f64>,
    pub validation_rounds_average: f64,
    pub unmet_before_delivery_average: f64,
    pub amendments_requested_average: f64,
    pub delivery_rejections_average: f64,
    pub rework_share: f64,
    pub clean_share: f64,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Comparison {
    pub by_specs: Vec<Group>,
    pub by_implementer_model: Vec<Group>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SddReport {
    pub period: String,
    pub tasks: Vec<SddRecord>,
    pub comparison: Comparison,
}

fn average(values: &[f64]) -> Option<f64> {
    (!values.is_empty()).then(|| values.iter().sum::<f64>() / values.len() as f64)
}

fn median(mut values: Vec<f64>) -> Option<f64> {
    values.sort_by(f64::total_cmp);
    let middle = values.len() / 2;
    match values.len() {
        0 => None,
        len if len % 2 == 1 => Some(values[middle]),
        _ => Some((values[middle - 1] + values[middle]) / 2.0),
    }
}

fn dollars_of(micros: i64) -> f64 {
    micros as f64 / 1_000_000.0
}

fn group(name: &str, records: &[&SddRecord]) -> Group {
    let count = records.len().max(1) as f64;
    let mean = |field: fn(&SddRecord) -> i64| records.iter().map(|record| field(record) as f64).sum::<f64>() / count;
    let share = |test: fn(&SddRecord) -> bool| records.iter().filter(|record| test(record)).count() as f64 / count;
    let costs: Vec<f64> = records.iter().filter_map(|record| record.cost_micros).map(dollars_of).collect();
    let delivery: Vec<f64> = records.iter().filter_map(|record| record.minutes_to_delivery).map(|minutes| minutes as f64).collect();
    Group {
        group: name.to_owned(),
        tasks: records.len(),
        enough: records.len() >= ENOUGH_TASKS,
        cost_usd_median: median(costs.clone()),
        cost_usd_average: average(&costs),
        tasks_with_cost: costs.len(),
        minutes_to_delivery_median: median(delivery),
        validation_rounds_average: mean(|record| record.validation_rounds),
        unmet_before_delivery_average: mean(|record| record.unmet_before_delivery),
        amendments_requested_average: mean(|record| record.amendments_requested),
        delivery_rejections_average: mean(|record| record.delivery_rejections),
        rework_share: share(SddRecord::reworked),
        clean_share: share(SddRecord::clean),
    }
}

/// The records of tasks that ended in `period` before `now`, and how the groups of them compare.
pub fn report(records: &[SddRecord], period: Period, now: Millis) -> SddReport {
    let since = period.days().map(|days| now - days * DAY_MS);
    let mut tasks: Vec<SddRecord> = records.iter().filter(|record| since.is_none_or(|since| record.done_at >= since)).cloned().collect();
    tasks.sort_by(|a, b| b.done_at.cmp(&a.done_at).then_with(|| a.task_id.cmp(&b.task_id)));
    let by_specs = SpecsLevel::ALL.iter().filter_map(|level| {
        let members: Vec<&SddRecord> = tasks.iter().filter(|record| record.specs == *level).collect();
        (!members.is_empty()).then(|| group(level.as_str(), &members))
    }).collect();
    let mut by_model: BTreeMap<&str, Vec<&SddRecord>> = BTreeMap::new();
    for record in tasks.iter().filter(|record| record.specs.approved()) {
        if let Some(model) = record.implementer_model() {
            by_model.entry(model).or_default().push(record);
        }
    }
    let by_implementer_model = by_model.iter().map(|(model, members)| group(model, members)).collect();
    SddReport { period: period.as_str().to_owned(), tasks, comparison: Comparison { by_specs, by_implementer_model } }
}

/// Dollars on the wire, micros in memory: a figure Alondra does not have stays null.
mod dollars {
    use serde::{Deserialize, Deserializer, Serializer};

    pub fn serialize<S: Serializer>(micros: &Option<i64>, out: S) -> Result<S::Ok, S::Error> {
        match micros {
            Some(micros) => out.serialize_f64(*micros as f64 / 1_000_000.0),
            None => out.serialize_none(),
        }
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(input: D) -> Result<Option<i64>, D::Error> {
        Ok(Option::<f64>::deserialize(input)?.map(|dollars| (dollars * 1_000_000.0).round() as i64))
    }
}

#[cfg(test)]
#[path = "sdd_tests.rs"]
mod tests;
