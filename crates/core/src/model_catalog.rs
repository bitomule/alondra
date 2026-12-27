//! The model catalog (`catalog/models.toml` of the public repository): what a provider does not say
//! of a model. It is only data: nothing in it runs or chooses a model.
// implements: model-catalog
use std::collections::BTreeSet;
use std::sync::{Arc, LazyLock, RwLock};

use serde::Deserialize;

use crate::accounts::Provider;
use crate::model_prices::{model_id, Price};

pub const SHIPPED: &str = include_str!("../../../catalog/models.toml");
/// The copy of a downloaded catalog in Alondra's home.
pub const SAVED_FILE: &str = "model-catalog.toml";
pub const FORMAT: u64 = 1;
pub const MAX_BYTES: usize = 64 * 1024;
const MAX_NAME_CHARS: usize = 40;

#[derive(Clone, Debug, PartialEq)]
pub struct Catalog {
    pub revision: u64,
    pub models: Vec<CatalogModel>,
    pub broken: Vec<BrokenVersion>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct CatalogModel {
    pub provider: Provider,
    pub model: String,
    pub name: Option<String>,
    pub price: Option<Price>,
    /// The first version of its provider's program that offers it.
    pub requires: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct BrokenVersion {
    pub program: String,
    pub version: String,
    #[serde(default)]
    pub reason: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CatalogError {
    Unreadable(String),
    NewerFormat(u64),
    Invalid(String),
}

impl std::fmt::Display for CatalogError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Unreadable(why) => write!(f, "the catalog cannot be read: {why}"),
            Self::NewerFormat(format) => write!(f, "the catalog has format {format}, which needs a newer Alondra"),
            Self::Invalid(why) => write!(f, "the catalog is not valid: {why}"),
        }
    }
}

#[derive(Deserialize)]
struct File {
    revision: Option<u64>,
    #[serde(default, rename = "model")]
    models: Vec<Entry>,
    #[serde(default)]
    broken: Vec<BrokenVersion>,
}

#[derive(Deserialize)]
struct Entry {
    id: String,
    name: Option<String>,
    price: Option<Price>,
    requires: Option<String>,
}

pub fn parse(bytes: &[u8]) -> Result<Catalog, CatalogError> {
    let text = std::str::from_utf8(bytes).map_err(|error| CatalogError::Unreadable(error.to_string()))?;
    let table: toml::Table = toml::from_str(text).map_err(|error| CatalogError::Unreadable(error.to_string()))?;
    let format = table.get("format").and_then(toml::Value::as_integer).and_then(|format| u64::try_from(format).ok())
        .ok_or_else(|| CatalogError::Invalid("it has no format".into()))?;
    if format > FORMAT {
        return Err(CatalogError::NewerFormat(format));
    }
    let file: File = table.try_into().map_err(|error: toml::de::Error| CatalogError::Invalid(error.to_string()))?;
    check(file)
}

fn check(file: File) -> Result<Catalog, CatalogError> {
    let invalid = |why: String| CatalogError::Invalid(why);
    let revision = file.revision.filter(|revision| *revision >= 1).ok_or_else(|| invalid("it has no revision of 1 or more".into()))?;
    if file.models.is_empty() {
        return Err(invalid("it has no model".into()));
    }
    let mut listed = BTreeSet::new();
    let mut models = Vec::with_capacity(file.models.len());
    for entry in file.models {
        let id = entry.id;
        let (provider, model) = id.split_once('/')
            .and_then(|(provider, model)| Some((Provider::parse(provider).ok()?, model)))
            .filter(|(_, model)| !model.is_empty())
            .ok_or_else(|| invalid(format!("{id} is not provider/model")))?;
        if !listed.insert(id.clone()) {
            return Err(invalid(format!("{id} is listed twice")));
        }
        if entry.name.as_deref().is_some_and(|name| name.trim().is_empty() || name.chars().count() > MAX_NAME_CHARS || name.chars().any(char::is_control)) {
            return Err(invalid(format!("the name of {id} is empty, has a line break or is over {MAX_NAME_CHARS} characters")));
        }
        if entry.price.is_some_and(|price| !price.is_valid()) {
            return Err(invalid(format!("the price of {id} needs every value above 0")));
        }
        if entry.requires.as_deref().is_some_and(|version| crate::update::parse(version).is_none()) {
            return Err(invalid(format!("{id} needs a version that is not a version")));
        }
        models.push(CatalogModel { provider, model: model.to_owned(), name: entry.name, price: entry.price, requires: entry.requires });
    }
    for broken in &file.broken {
        if Provider::parse(&broken.program).is_err() {
            return Err(invalid(format!("a version known to fail belongs to the program {}", broken.program)));
        }
        if crate::update::parse(&broken.version).is_none() {
            return Err(invalid(format!("{} has a version known to fail that is not a version", broken.program)));
        }
    }
    Ok(Catalog { revision, models, broken: file.broken })
}

pub fn shipped() -> Catalog {
    parse(SHIPPED.as_bytes()).expect("the shipped catalog is valid")
}

/// The newer of a saved copy and `shipped`, and whether it is the saved one.
pub fn newer_of(saved: Option<&[u8]>, shipped: Catalog) -> (Catalog, bool) {
    match saved.and_then(|bytes| parse(bytes).ok()) {
        Some(saved) if saved.revision >= shipped.revision => (saved, true),
        _ => (shipped, false),
    }
}

static CURRENT: LazyLock<RwLock<Arc<Catalog>>> = LazyLock::new(|| RwLock::new(Arc::new(shipped())));

pub fn current() -> Arc<Catalog> {
    CURRENT.read().unwrap_or_else(std::sync::PoisonError::into_inner).clone()
}

pub fn set_current(catalog: Catalog) {
    *CURRENT.write().unwrap_or_else(std::sync::PoisonError::into_inner) = Arc::new(catalog);
}

impl Catalog {
    pub fn model(&self, provider: Provider, model: &str) -> Option<&CatalogModel> {
        let ids = [model_id(model, false), model_id(model, true)];
        ids.iter().find_map(|id| self.models.iter().find(|entry| entry.provider == provider && entry.model == *id))
    }

    /// The special name of a model, written with or without its provider.
    pub fn special_name(&self, model: &str) -> Option<String> {
        let (provider, bare) = crate::model_prices::split_provider(model);
        self.model(provider, bare)?.name.clone()
    }

    /// The names of the models `installed`, a release of the provider's program, does not offer yet,
    /// and the first release that offers them all.
    pub fn missing(&self, provider: Provider, installed: (u64, u64, u64)) -> Option<(Vec<String>, String)> {
        let later: Vec<_> = self.models.iter().filter(|entry| entry.provider == provider)
            .filter_map(|entry| {
                let requires = entry.requires.as_deref()?;
                let release = crate::update::parse(requires)?;
                (release > installed).then(|| (entry, release, requires))
            }).collect();
        let needed = later.iter().max_by_key(|(_, release, _)| *release)?.2.to_owned();
        let names = later.iter().map(|(entry, ..)| entry.name.clone().unwrap_or_else(|| crate::model_label::model_label(&entry.model))).collect();
        Some((names, needed))
    }
}

#[cfg(test)]
#[path = "model_catalog_tests.rs"]
mod tests;
