//! The two public files with what Alondra knows of models: read from GitHub every 6 hours, checked,
//! kept whole in Alondra's home and held in memory. A file that cannot be used changes nothing.
// implements: model-catalog
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError, RwLock};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Duration;

use alondra_core::accounts::Provider;
use alondra_core::clock;
use alondra_core::model_catalog::{self, Catalog, CatalogError};
use alondra_core::model_label::model_name;
use alondra_core::model_prices::{self, Price, PriceBook, PriceList, PriceSource, UserModels};
use alondra_core::model_selection::AccountModelCatalog;
use alondra_view_model::models::{CHANGES_KEPT, Change, CheckOutcome, ModelChange, ModelsSnapshot, PriceRow};
use serde::{Deserialize, Serialize};

pub const CATALOG_URL: &str = "https://raw.githubusercontent.com/bitomule/alondra/main/catalog/models.toml";
pub const PRICES_URL: &str = "https://raw.githubusercontent.com/BerriAI/litellm/main/model_prices_and_context_window.json";
pub const CATALOG_FILE: &str = model_catalog::SAVED_FILE;
pub const PRICES_FILE: &str = "model-prices.json";
const STATE_FILE: &str = "model-data.json";
const EVERY: Duration = Duration::from_secs(6 * 3600);
const PRICES_EVERY_MS: i64 = 24 * 3_600_000;
const FETCH_TIMEOUT: Duration = Duration::from_secs(60);

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct Saved {
    catalog_etag: Option<String>,
    prices_etag: Option<String>,
    prices_asked_at: Option<i64>,
    checked_at: Option<i64>,
    outcome: Option<CheckOutcome>,
    changes: Vec<Change>,
}

/// The models the screen lists: those the accounts offer, by their exact version, and those used.
pub fn relevant_models<'a>(mut used: BTreeSet<(Provider, String)>, offered: impl IntoIterator<Item = &'a AccountModelCatalog>) -> BTreeSet<(Provider, String)> {
    used.extend(offered.into_iter().flat_map(|catalog| catalog.models.iter()
        .filter(|entry| !entry.hidden && entry.model.contains(['-', '.']))
        .map(|entry| (catalog.account.provider, model_prices::model_id(&entry.model, false).to_owned()))));
    used
}

pub type Relevant = Box<dyn Fn() -> BTreeSet<(Provider, String)> + Send + Sync>;
/// Called whenever what the screen shows or what a model costs may have changed.
pub type Changed = Box<dyn Fn() + Send + Sync>;

pub struct ModelData {
    home: PathBuf,
    catalog_url: String,
    prices_url: String,
    saved: Mutex<Saved>,
    catalog: RwLock<Arc<Catalog>>,
    listed: RwLock<Arc<PriceList>>,
    one_check: tokio::sync::Mutex<()>,
    checks: AtomicU64,
    checking: AtomicBool,
    relevant: Relevant,
    changed: Changed,
}

enum Fetched {
    Unchanged,
    New(Vec<u8>, Option<String>),
}

enum Failed {
    NoConnection,
    Server(u16),
    TooLarge,
}

impl From<Failed> for CheckOutcome {
    fn from(failed: Failed) -> Self {
        match failed {
            Failed::NoConnection => Self::NoConnection,
            Failed::Server(status) => Self::Server(status),
            Failed::TooLarge => Self::TooLarge,
        }
    }
}

/// A GET that says nothing of the user: the version, what it accepts and the copy it already has.
async fn fetch(url: &str, etag: Option<&str>, limit: usize) -> Result<Fetched, Failed> {
    let client = alondra_engine_ports::web::client().timeout(FETCH_TIMEOUT)
        .user_agent(concat!("alondrad/", env!("CARGO_PKG_VERSION"))).build().map_err(|_| Failed::NoConnection)?;
    let mut request = client.get(url).header("accept", "*/*");
    if let Some(etag) = etag {
        request = request.header("if-none-match", etag);
    }
    let mut response = request.send().await.map_err(|_| Failed::NoConnection)?;
    if response.status() == reqwest::StatusCode::NOT_MODIFIED {
        return Ok(Fetched::Unchanged);
    }
    if response.status() != reqwest::StatusCode::OK {
        return Err(Failed::Server(response.status().as_u16()));
    }
    let etag = response.headers().get("etag").and_then(|value| value.to_str().ok()).map(str::to_owned);
    let mut body = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|_| Failed::NoConnection)? {
        if body.len() + chunk.len() > limit {
            return Err(Failed::TooLarge);
        }
        body.extend_from_slice(&chunk);
    }
    Ok(Fetched::New(body, etag))
}

/// Whole or not at all: a daemon stopped halfway leaves the file as it was.
fn save(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let staged = path.with_extension("tmp");
    std::fs::write(&staged, bytes)?;
    std::fs::rename(staged, path)
}

/// The newer of the saved copy and the one inside Alondra.
fn catalog_at_start(home: &Path, shipped: Catalog) -> (Catalog, bool) {
    model_catalog::newer_of(std::fs::read(home.join(CATALOG_FILE)).ok().as_deref(), shipped)
}

impl ModelData {
    /// Reads what an earlier run saved. Nothing else of the process sees it until [`Self::publish`].
    pub fn open(home: PathBuf, catalog_url: String, prices_url: String, relevant: Relevant, changed: Changed) -> Arc<Self> {
        let mut saved: Saved = std::fs::read(home.join(STATE_FILE)).ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok()).unwrap_or_default();
        let (catalog, from_saved) = catalog_at_start(&home, model_catalog::shipped());
        if !from_saved {
            saved.catalog_etag = None;
        }
        let listed = std::fs::read(home.join(PRICES_FILE)).ok().and_then(|bytes| PriceList::from_saved(&bytes));
        if listed.is_none() {
            saved.prices_etag = None;
        }
        Arc::new(Self {
            home, catalog_url, prices_url, saved: Mutex::new(saved),
            catalog: RwLock::new(Arc::new(catalog)), listed: RwLock::new(Arc::new(listed.unwrap_or_default())),
            one_check: Default::default(), checks: AtomicU64::new(0), checking: AtomicBool::new(false), relevant, changed,
        })
    }

    /// Puts what was read, and the user's file, where every name and price of the process is asked.
    pub fn publish(&self) {
        model_catalog::set_current((*self.catalog()).clone());
        model_prices::set_listed((*self.listed()).clone());
        model_prices::watch_user_file(self.home.join(model_prices::USER_FILE));
    }

    fn catalog(&self) -> Arc<Catalog> {
        self.catalog.read().unwrap_or_else(PoisonError::into_inner).clone()
    }

    fn listed(&self) -> Arc<PriceList> {
        self.listed.read().unwrap_or_else(PoisonError::into_inner).clone()
    }

    fn user(&self) -> UserModels {
        std::fs::read_to_string(self.home.join(model_prices::USER_FILE)).map(|text| UserModels::parse(&text)).unwrap_or_default()
    }

    fn book(&self) -> PriceBook {
        PriceBook { user: self.user().prices, listed: (*self.listed()).clone() }
    }

    pub fn price_of(&self, provider: Provider, model: &str) -> Option<(Price, PriceSource)> {
        self.book().price(&self.catalog(), provider, model)
    }

    /// The public addresses, unless a test sets its own.
    pub fn urls(env: impl Fn(&str) -> Option<String>) -> (String, String) {
        let or = |name, default: &str| env(name).filter(|url| !url.is_empty()).unwrap_or_else(|| default.to_owned());
        (or("ALONDRA_CATALOG_URL", CATALOG_URL), or("ALONDRA_PRICES_URL", PRICES_URL))
    }

    fn saved(&self) -> std::sync::MutexGuard<'_, Saved> {
        self.saved.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn automatic(&self) -> bool {
        self.user().update_automatically
    }

    /// Writes the switch in the user's file, leaving every other line of theirs as it was.
    pub fn set_automatic(&self, on: bool) -> std::io::Result<()> {
        let path = self.home.join(model_prices::USER_FILE);
        let text = match std::fs::read_to_string(&path) {
            Ok(text) => text,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => String::new(),
            Err(error) => return Err(error),
        };
        save(&path, model_prices::with_switch(&text, on).as_bytes())?;
        (self.changed)();
        Ok(())
    }

    pub async fn run(self: Arc<Self>) {
        clock::sleep(Duration::from_secs(30 + u64::from_str_radix(&crate::auth::random_hex(2), 16).unwrap_or(0) % 300)).await;
        loop {
            self.check_automatically(alondra_core::now_millis()).await;
            clock::sleep(EVERY).await;
        }
    }

    pub async fn check_automatically(&self, now: i64) {
        if self.automatic() {
            self.check(now, false).await;
        }
    }

    /// One check at a time: whoever asks while one runs gets its result.
    pub async fn check(&self, now: i64, asked: bool) {
        let seen = self.checks.load(Ordering::SeqCst);
        let _one = self.one_check.lock().await;
        if self.checks.load(Ordering::SeqCst) != seen {
            return;
        }
        self.checking.store(true, Ordering::SeqCst);
        (self.changed)();
        let before = self.known();
        let catalog = self.check_catalog().await;
        let ask_prices = asked || self.saved().prices_asked_at.is_none_or(|at| now - at >= PRICES_EVERY_MS);
        let prices = if ask_prices { self.check_prices(now).await } else { Ok(false) };
        let outcome = match (catalog, prices) {
            (Err(failed), _) | (Ok(_), Err(failed)) => failed,
            (Ok(catalog), Ok(prices)) if catalog || prices => CheckOutcome::Updated,
            _ => CheckOutcome::UpToDate,
        };
        let changes = changes(&before, &self.known(), now);
        let written = {
            let mut saved = self.saved();
            saved.checked_at = Some(now);
            saved.outcome = Some(outcome);
            saved.changes.splice(0..0, changes);
            saved.changes.truncate(CHANGES_KEPT);
            serde_json::to_vec(&*saved)
        };
        if let Err(error) = written.map_err(std::io::Error::other).and_then(|bytes| save(&self.home.join(STATE_FILE), &bytes)) {
            log!("cannot record the check of the model catalog: {error}");
        }
        self.checks.fetch_add(1, Ordering::SeqCst);
        self.checking.store(false, Ordering::SeqCst);
        (self.changed)();
    }

    async fn check_catalog(&self) -> Result<bool, CheckOutcome> {
        let etag = self.saved().catalog_etag.clone();
        let (bytes, etag) = match fetch(&self.catalog_url, etag.as_deref(), model_catalog::MAX_BYTES).await? {
            Fetched::Unchanged => return Ok(false),
            Fetched::New(bytes, etag) => (bytes, etag),
        };
        let catalog = model_catalog::parse(&bytes).map_err(|error| {
            log!("{error}");
            match error {
                CatalogError::NewerFormat(_) => CheckOutcome::NeedsNewer,
                CatalogError::Unreadable(_) | CatalogError::Invalid(_) => CheckOutcome::Unreadable,
            }
        })?;
        let current = self.catalog();
        if catalog.revision < current.revision {
            return Err(CheckOutcome::Older);
        }
        save(&self.home.join(CATALOG_FILE), &bytes).map_err(|error| {
            log!("cannot save the model catalog: {error}");
            CheckOutcome::Unreadable
        })?;
        self.saved().catalog_etag = etag;
        let differs = catalog != *current;
        model_catalog::set_current(catalog.clone());
        *self.catalog.write().unwrap_or_else(PoisonError::into_inner) = Arc::new(catalog);
        Ok(differs)
    }

    async fn check_prices(&self, now: i64) -> Result<bool, CheckOutcome> {
        let etag = {
            let mut saved = self.saved();
            saved.prices_asked_at = Some(now);
            saved.prices_etag.clone()
        };
        let (bytes, etag) = match fetch(&self.prices_url, etag.as_deref(), model_prices::MAX_LIST_BYTES).await {
            Ok(Fetched::Unchanged) => return Ok(false),
            Ok(Fetched::New(bytes, etag)) => (bytes, etag),
            Err(Failed::TooLarge) => return Err(CheckOutcome::PricesUnusable),
            Err(failed) => return Err(failed.into()),
        };
        let list = PriceList::from_litellm(&bytes).ok_or(CheckOutcome::PricesUnusable)?;
        let differs = list != *self.listed();
        serde_json::to_vec(&list).map_err(std::io::Error::other)
            .and_then(|bytes| save(&self.home.join(PRICES_FILE), &bytes))
            .map_err(|error| {
                log!("cannot save the public prices: {error}");
                CheckOutcome::PricesUnusable
            })?;
        self.saved().prices_etag = etag;
        model_prices::set_listed(list.clone());
        *self.listed.write().unwrap_or_else(PoisonError::into_inner) = Arc::new(list);
        Ok(differs)
    }

    /// The name, input and output price of each model the screen lists.
    fn known(&self) -> BTreeMap<String, PriceRow> {
        let catalog = self.catalog();
        let book = self.book();
        (self.relevant)().into_iter().map(|(provider, model)| {
            let id = format!("{}/{}", provider.as_str(), model_prices::model_id(&model, false));
            let price = book.price(&catalog, provider, &model).map(|(price, source)| (price.input, price.output, source));
            let special = catalog.model(provider, &model).and_then(|entry| entry.name.clone());
            (id.clone(), PriceRow { name: special.unwrap_or_else(|| model_name(&id)), id, price })
        }).collect()
    }

    pub fn snapshot(&self) -> ModelsSnapshot {
        let rows = self.known().into_values().collect();
        let saved = self.saved();
        ModelsSnapshot {
            automatic: self.automatic(),
            checking: self.checking.load(Ordering::SeqCst),
            checked_minutes_ago: saved.checked_at.map(|at| (alondra_core::now_millis() - at).max(0) / 60_000),
            outcome: saved.outcome,
            changes: saved.changes.clone(),
            rows,
            mistakes: self.user().mistakes,
        }
    }
}

/// What an update changed of the listed models: a first price, another price or another name.
fn changes(before: &BTreeMap<String, PriceRow>, after: &BTreeMap<String, PriceRow>, at: i64) -> Vec<Change> {
    after.iter().filter_map(|(id, now)| {
        let was = before.get(id)?;
        let change = match (was.price, now.price) {
            (None, Some((input, output, _))) => ModelChange::New { name: now.name.clone(), input, output },
            (Some((input, output, _)), Some((new_input, new_output, _))) if (input, output) != (new_input, new_output) =>
                ModelChange::Price { name: now.name.clone(), from: [input, output], to: [new_input, new_output] },
            _ if was.name != now.name => ModelChange::Renamed { from: was.name.clone(), to: now.name.clone() },
            _ => return None,
        };
        Some(Change { at, change })
    }).collect()
}

#[cfg(test)]
#[path = "model_data_tests.rs"]
mod tests;
