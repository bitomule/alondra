//! What the "Models and prices" screen of Settings is built from.
// implements: settings-screen/models-and-prices
use alondra_core::model_prices::{PriceSource, UserMistake};
use serde::{Deserialize, Serialize};

pub const MODELS_KEY: &str = "model_prices";
pub const CHANGES_KEPT: usize = 20;

/// How the last check of the catalog and of the public prices ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CheckOutcome {
    Updated,
    UpToDate,
    NoConnection,
    Server(u16),
    Unreadable,
    TooLarge,
    Older,
    NeedsNewer,
    PricesUnusable,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ModelChange {
    New { name: String, input: f64, output: f64 },
    Price { name: String, from: [f64; 2], to: [f64; 2] },
    Renamed { from: String, to: String },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Change {
    pub at: i64,
    #[serde(flatten)]
    pub change: ModelChange,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PriceRow {
    /// `provider/model`.
    pub id: String,
    pub name: String,
    /// Input and output, in dollars per million tokens, and where they come from.
    pub price: Option<(f64, f64, PriceSource)>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ModelsSnapshot {
    pub automatic: bool,
    pub checking: bool,
    pub checked_minutes_ago: Option<i64>,
    pub outcome: Option<CheckOutcome>,
    /// Newest first.
    pub changes: Vec<Change>,
    pub rows: Vec<PriceRow>,
    pub mistakes: Vec<UserMistake>,
}
