//! What a role with no chosen model says it uses.
use alondra_core::accounts::{AccountKey, Provider};
use alondra_core::model_selection::{AccountModelCatalog, CatalogModel};

use super::*;

fn catalog(provider: Provider, native_default: Option<&str>) -> AccountModelCatalog {
    let model = CatalogModel { model: "the-model".into(), display_name: "The model".into(), reasoning_efforts: vec!["high".into()],
        default_reasoning_effort: Some("high".into()), context_window: Some(128_000), input_modalities: vec!["text".into()], is_default: false, hidden: false };
    AccountModelCatalog { account: AccountKey::native(provider), revision: "catalog".into(), measured_at: 1_000,
        native_default: native_default.map(str::to_owned), models: vec![model] }
}

/// A Mac with an account of Claude and one of Codex, no model chosen for any role, and `catalogs`.
fn mac(catalogs: Vec<AccountModelCatalog>) -> (DomainState, LiveSnapshot) {
    let (mut state, live) = accounts_fixture();
    let mut codex = state.accounts[0].clone();
    codex.provider = Provider::Codex;
    state.accounts.retain(|account| account.provider != Provider::Codex);
    state.accounts.push(codex);
    state.model_catalogs = catalogs;
    state.model_profiles.clear();
    state.model_profiles_version = alondra_core::model_selection::profiles_version(&state.model_profiles);
    assert!(state.journal_every_task());
    (state, live)
}

fn role(view: &View, title: &str) -> Row {
    view.sections.iter().flat_map(|section| &section.items).find_map(|item| match item { Item::Row(row) if row.title == title => Some(row.clone()), _ => None })
        .unwrap_or_else(|| panic!("no row {title}"))
}

fn line(catalogs: Vec<AccountModelCatalog>, lang: Lang, title: &str) -> String {
    let (state, live) = mac(catalogs);
    role(&render(&state, &live, Client::Tui, lang, "accounts", ""), title).subtitle.expect("a role says its model")
}

// spec: settings-screen/default-model/names-the-providers-default [unit]
#[test]
fn a_role_with_no_chosen_model_names_its_providers_default() {
    let catalogs = || vec![catalog(Provider::Claude, Some("the-model"))];
    assert_eq!(line(catalogs(), Lang::En, "Claude · Implementation"), "Claude's default model");
    assert_eq!(line(catalogs(), Lang::Es, "Claude · Implementación"), "El modelo predeterminado de Claude");
}

// spec: settings-screen/default-model/before-the-models-are-read [unit]
#[test]
fn before_the_models_are_read_the_row_names_the_providers_default() {
    assert_eq!(line(vec![], Lang::En, "Codex · Design"), "Codex's default model");
}

// spec: settings-screen/default-model/no-default-known [unit]
#[test]
fn a_provider_with_no_default_asks_for_a_choice() {
    let catalogs = || vec![catalog(Provider::Codex, None)];
    assert_eq!(line(catalogs(), Lang::En, "Codex · Review"), "Codex doesn't say which model it uses by default: choose one");
    assert_eq!(line(catalogs(), Lang::Es, "Codex · Revisión"), "Codex no dice qué modelo usa por defecto: elige uno");
}

/// Every text a person reads on the model rows and their menus, and on a role's form.
fn texts(value: &serde_json::Value, found: &mut Vec<String>) {
    match value {
        serde_json::Value::Object(fields) => for (name, value) in fields {
            match value {
                serde_json::Value::String(text) if ["title", "subtitle", "label", "description", "disabled_reason", "help"].contains(&name.as_str()) => found.push(text.clone()),
                other => texts(other, found),
            }
        },
        serde_json::Value::Array(items) => for item in items {
            texts(item, found);
        },
        _ => {}
    }
}

// spec: settings-screen/default-model/same-words-when-choosing [unit]
#[test]
fn choosing_a_model_uses_the_same_words() {
    for (lang, role_title, model, effort) in [
        (Lang::En, "Claude · Implementation", "Claude's default model", "The model's default"),
        (Lang::Es, "Claude · Implementación", "El modelo predeterminado de Claude", "El predeterminado del modelo"),
    ] {
        let (mut state, live) = mac(vec![catalog(Provider::Claude, Some("the-model"))]);
        let rows = render(&state, &live, Client::Tui, lang, "accounts", "");
        let row = role(&rows, role_title);
        let menu = row.actions.iter().flat_map(|action| &action.options).find(|option| option.id == "auto").expect("the model menu offers the default");
        assert_eq!(menu.label, model);
        let form_view = render(&state, &live, Client::Tui, lang, "model_profile:claude-implementation", "");
        let form = form_view.sections.iter().flat_map(|section| &section.items).find_map(|item| match item { Item::Form(form) => Some(form), _ => None }).unwrap();
        for (field, expected) in [("model", model), ("reasoning_effort", effort)] {
            let FieldKind::Choice { items } = &form.fields.iter().find(|candidate| candidate.id == field).unwrap().kind else { panic!("{field} is a choice") };
            assert_eq!(items.iter().find(|item| item.id == "auto").unwrap().label, expected);
        }
        let candidate = alondra_core::model_selection::ModelCandidate { model: "the-model".into(), reasoning_effort: Some("high".into()) };
        state.model_profiles.entry(Provider::Claude).or_default().insert(alondra_core::model_selection::ModelProfile::Implementation,
            alondra_core::model_selection::RoleModelPolicy::OrderedCandidates { candidates: vec![candidate] });
        state.model_profiles_version = alondra_core::model_selection::profiles_version(&state.model_profiles);
        let chosen = render(&state, &live, Client::Tui, lang, "accounts", "");
        let efforts = role(&chosen, role_title).actions.into_iter().flat_map(|action| action.options).find(|option| option.id == "effort:auto").expect("the effort menu");
        assert_eq!(efforts.label, effort);
        let mut read = vec![];
        let sections: Vec<_> = rows.sections.iter().chain(&chosen.sections).filter(|section| section.id == "model_profiles").collect();
        texts(&serde_json::to_value(sections).unwrap(), &mut read);
        texts(&serde_json::to_value(&form_view.sections).unwrap(), &mut read);
        assert!(!read.is_empty());
        for text in read {
            for word in ["native", "advertised", "nativ", "comunica"] {
                assert!(!text.to_lowercase().contains(word), "{word}: {text}");
            }
        }
    }
}

const SETTINGS_SCREEN_BOUNDARY: &str = include_str!("../../../specs/settings-screen/boundary.toml");

// spec: settings-screen/boundary/depends-on-no-component [unit]
#[test]
fn the_settings_screen_depends_on_no_other_component() {
    let listed: Vec<&str> = SETTINGS_SCREEN_BOUNDARY.lines().filter_map(|line| line.strip_prefix("depends_on")).map(|rest| rest.trim_start().trim_start_matches('=').trim()).collect();
    assert_eq!(listed, ["[]"], "the Settings screen");
}
