//! What a million tokens of each exact model cost in dollars, and where each price comes from.
// implements: model-catalog
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Arc, LazyLock, Mutex, MutexGuard, PoisonError};
use std::time::SystemTime;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::accounts::Provider;
use crate::metrics::report::Tokens;
use crate::model_catalog::Catalog;

pub const SHIPPED_PRICES: &str = include_str!("../../../catalog/shipped-prices.json");
pub const MAX_LIST_BYTES: usize = 32 * 1024 * 1024;
/// Above this the entry of a public list is taken for a mistake.
const MAX_LISTED_USD: f64 = 1_000.0;
pub const USER_FILE: &str = "models.toml";
const SWITCH: &str = "update_automatically";

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Price {
    pub input: f64,
    pub output: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cache_read: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cache_write: Option<f64>,
}

impl Price {
    pub fn is_valid(&self) -> bool {
        [Some(self.input), Some(self.output), self.cache_read, self.cache_write]
            .into_iter().flatten().all(|value| value.is_finite() && value > 0.0)
    }

    /// Cache tokens with no price of their own cost as input.
    pub fn cost_micros(&self, tokens: Tokens) -> i64 {
        let of = |count: i64, price: f64| count.max(0) as f64 * price;
        (of(tokens.input, self.input) + of(tokens.output, self.output)
            + of(tokens.cache_read, self.cache_read.unwrap_or(self.input))
            + of(tokens.cache_write, self.cache_write.unwrap_or(self.input))).round() as i64
    }

    /// Input, output, cache read and cache write.
    pub fn per_million(&self) -> [f64; 4] {
        [self.input, self.output, self.cache_read.unwrap_or(self.input), self.cache_write.unwrap_or(self.input)]
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PriceSource {
    Yours,
    Corrected,
    Litellm,
    Shipped,
}

/// The provider a model id names, or the one its id family belongs to, and the id without it.
pub fn split_provider(model: &str) -> (Provider, &str) {
    if let Some((prefix, bare)) = model.split_once('/')
        && let Ok(provider) = Provider::parse(prefix) {
        return (provider, bare);
    }
    let provider = if model.starts_with("gpt-") { Provider::Codex }
        else if model.starts_with("gemini-") { Provider::Antigravity }
        else { Provider::Claude };
    (provider, model)
}

/// An exact model version as prices name it: no context suffix and, on request, no release date.
pub fn model_id(model: &str, undated: bool) -> &str {
    let base = model.split('[').next().unwrap_or(model).trim();
    match base.rsplit_once('-') {
        Some((id, date)) if undated && base.starts_with("claude-") && date.len() == 8 && date.bytes().all(|byte| byte.is_ascii_digit()) => id,
        _ => base,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Maker {
    Anthropic,
    Openai,
    Gemini,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Listed {
    pub maker: Maker,
    #[serde(flatten)]
    pub price: Price,
}

/// The models of Claude, Codex and Antigravity of a public price list, by bare id.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct PriceList(pub BTreeMap<String, Listed>);

impl PriceList {
    pub fn from_saved(bytes: &[u8]) -> Option<Self> {
        let list: Self = serde_json::from_slice(bytes).ok()?;
        (!list.0.is_empty()).then_some(list)
    }

    /// LiteLLM's list reduced to what Alondra keeps; nothing when it holds none of it.
    pub fn from_litellm(bytes: &[u8]) -> Option<Self> {
        let models: BTreeMap<String, Value> = serde_json::from_slice(bytes).ok()?;
        let kept: BTreeMap<String, Listed> = models.iter().filter_map(|(key, entry)| listed(key, entry)).collect();
        (!kept.is_empty()).then_some(Self(kept))
    }

    fn price(&self, provider: Provider, model: &str) -> Option<Price> {
        [model_id(model, false), model_id(model, true)].into_iter().find_map(|id| {
            let listed = self.0.get(id)?;
            let takes = match provider {
                Provider::Claude => listed.maker == Maker::Anthropic,
                Provider::Codex => listed.maker == Maker::Openai,
                Provider::Antigravity => true,
            };
            takes.then_some(listed.price)
        })
    }
}

fn listed(key: &str, entry: &Value) -> Option<(String, Listed)> {
    let (maker, id, family) = match entry.get("litellm_provider")?.as_str()? {
        "anthropic" => (Maker::Anthropic, key, "claude-"),
        "openai" => (Maker::Openai, key, "gpt-"),
        "gemini" => (Maker::Gemini, key.strip_prefix("gemini/").unwrap_or(key), "gemini-"),
        _ => return None,
    };
    if id.contains('/') || !id.starts_with(family) || entry.get("mode").is_some_and(|mode| !matches!(mode.as_str(), Some("chat" | "responses"))) {
        return None;
    }
    let per_million = |field: &str| -> Result<Option<f64>, ()> {
        match entry.get(field) {
            None | Some(Value::Null) => Ok(None),
            Some(value) => {
                let usd = (value.as_f64().ok_or(())? * 1e12).round() / 1e6;
                (usd > 0.0 && usd <= MAX_LISTED_USD).then_some(Some(usd)).ok_or(())
            }
        }
    };
    let price = Price {
        input: per_million("input_cost_per_token").ok()??,
        output: per_million("output_cost_per_token").ok()??,
        cache_read: per_million("cache_read_input_token_cost").ok()?,
        cache_write: per_million("cache_creation_input_token_cost").ok()?,
    };
    Some((id.to_owned(), Listed { maker, price }))
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UserMistake {
    Unreadable,
    Missing { model: String, field: String },
    NotPositive { model: String, field: String },
}

/// What the user wrote in `models.toml`: their own prices and the switch of the automatic update.
#[derive(Clone, Debug, PartialEq)]
pub struct UserModels {
    pub update_automatically: bool,
    pub prices: BTreeMap<String, Price>,
    pub mistakes: Vec<UserMistake>,
}

impl Default for UserModels {
    fn default() -> Self {
        Self { update_automatically: true, prices: BTreeMap::new(), mistakes: Vec::new() }
    }
}

impl UserModels {
    pub fn parse(text: &str) -> Self {
        let mut user = Self::default();
        let Ok(table) = toml::from_str::<toml::Table>(text) else {
            user.update_automatically = !switched_off(text);
            user.mistakes.push(UserMistake::Unreadable);
            return user;
        };
        user.update_automatically = table.get(SWITCH).and_then(toml::Value::as_bool).unwrap_or(true);
        for (model, price) in table.get("prices").and_then(toml::Value::as_table).into_iter().flatten() {
            match user_price(model, price) {
                Ok(price) => { user.prices.insert(model.clone(), price); }
                Err(mistake) => user.mistakes.push(mistake),
            }
        }
        user
    }
}

fn user_price(model: &str, value: &toml::Value) -> Result<Price, UserMistake> {
    let read = |field: &'static str| -> Result<Option<f64>, UserMistake> {
        let Some(value) = value.get(field) else { return Ok(None) };
        value.as_float().or_else(|| value.as_integer().map(|whole| whole as f64))
            .filter(|usd| usd.is_finite() && *usd > 0.0)
            .map(Some)
            .ok_or_else(|| UserMistake::NotPositive { model: model.to_owned(), field: field.to_owned() })
    };
    let needed = |field: &'static str| read(field)?.ok_or_else(|| UserMistake::Missing { model: model.to_owned(), field: field.to_owned() });
    Ok(Price { input: needed("input")?, output: needed("output")?, cache_read: read("cache_read")?, cache_write: read("cache_write")? })
}

fn top_level(text: &str) -> impl Iterator<Item = &str> {
    text.lines().take_while(|line| !line.trim_start().starts_with('['))
}

fn is_switch(line: &str) -> bool {
    line.trim_start().strip_prefix(SWITCH).is_some_and(|rest| rest.trim_start().starts_with('='))
}

fn switched_off(text: &str) -> bool {
    top_level(text).any(|line| is_switch(line) && line.split_once('=').is_some_and(|(_, value)| value.trim().starts_with("false")))
}

/// The user's file with the switch set, every other line of theirs as it was.
pub fn with_switch(text: &str, on: bool) -> String {
    let line = format!("{SWITCH} = {on}");
    let at = top_level(text).position(is_switch);
    let mut lines: Vec<&str> = text.lines().collect();
    match at {
        Some(at) => lines[at] = &line,
        None => lines.insert(0, &line),
    }
    let mut out = lines.join("\n");
    out.push('\n');
    out
}

/// What a set of rows was estimated at, and the tokens of models nobody priced.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Estimate {
    pub micros: Option<i64>,
    pub unpriced_tokens: i64,
}

impl Estimate {
    pub fn add(&mut self, micros: Option<i64>, unpriced: i64) {
        if let Some(micros) = micros {
            *self.micros.get_or_insert(0) += micros;
        }
        self.unpriced_tokens += unpriced;
    }

    pub fn largest(self, other: Self) -> Self {
        Self { micros: self.micros.max(other.micros), unpriced_tokens: self.unpriced_tokens.max(other.unpriced_tokens) }
    }
}

/// The sources of a price, in the order they are asked.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PriceBook {
    pub user: BTreeMap<String, Price>,
    pub listed: PriceList,
}

pub fn shipped_list() -> &'static PriceList {
    static SHIPPED: LazyLock<PriceList> = LazyLock::new(|| {
        PriceList::from_saved(SHIPPED_PRICES.as_bytes()).expect("the shipped prices are valid")
    });
    &SHIPPED
}

impl PriceBook {
    pub fn price(&self, catalog: &Catalog, provider: Provider, model: &str) -> Option<(Price, PriceSource)> {
        let ids = [model_id(model, false), model_id(model, true)];
        ids.iter().find_map(|id| self.user.get(&format!("{}/{id}", provider.as_str())))
            .map(|price| (*price, PriceSource::Yours))
            .or_else(|| Some((catalog.model(provider, model)?.price?, PriceSource::Corrected)))
            .or_else(|| Some((self.listed.price(provider, model)?, PriceSource::Litellm)))
            .or_else(|| Some((shipped_list().price(provider, model)?, PriceSource::Shipped)))
    }
}

/// What the running daemon holds: the public list in memory and the user's file, read again only
/// when it changes.
#[derive(Default)]
struct Held {
    book: Arc<PriceBook>,
    user_file: Option<PathBuf>,
    stamp: Option<(SystemTime, u64)>,
    user: Arc<UserModels>,
}

static HELD: LazyLock<Mutex<Held>> = LazyLock::new(Default::default);

fn held() -> MutexGuard<'static, Held> {
    let mut held = HELD.lock().unwrap_or_else(PoisonError::into_inner);
    let Some(path) = held.user_file.as_deref() else { return held };
    let stamp = std::fs::metadata(path).ok().and_then(|meta| Some((meta.modified().ok()?, meta.len())));
    if stamp != held.stamp {
        let user = stamp.and_then(|_| std::fs::read_to_string(path).ok()).map(|text| UserModels::parse(&text)).unwrap_or_default();
        held.book = Arc::new(PriceBook { user: user.prices.clone(), listed: held.book.listed.clone() });
        held.user = Arc::new(user);
        held.stamp = stamp;
    }
    held
}

pub fn watch_user_file(path: PathBuf) {
    let mut held = HELD.lock().unwrap_or_else(PoisonError::into_inner);
    held.user_file = Some(path);
    held.stamp = None;
    held.book = Arc::new(PriceBook { user: BTreeMap::new(), listed: held.book.listed.clone() });
    held.user = Arc::default();
}

pub fn set_listed(listed: PriceList) {
    let mut held = held();
    held.book = Arc::new(PriceBook { user: held.book.user.clone(), listed });
}

pub fn book() -> Arc<PriceBook> {
    held().book.clone()
}

/// The user's file as it is now.
pub fn user_models() -> Arc<UserModels> {
    held().user.clone()
}

/// The price in use for a model written with or without its provider.
pub fn price_of(model: &str) -> Option<(Price, PriceSource)> {
    let (provider, bare) = split_provider(model);
    book().price(&crate::model_catalog::current(), provider, bare)
}

#[cfg(test)]
#[path = "model_prices_tests.rs"]
mod tests;
