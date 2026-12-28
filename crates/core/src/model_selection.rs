use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::accounts::{AccountKey, Provider};

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
#[serde(deny_unknown_fields)]
pub struct ModelKey {
    pub provider: Provider,
    pub model: String,
}

impl ModelKey {
    pub fn wire_id(&self) -> String { format!("{}/{}", self.provider.as_str(), self.model) }
    /// Whether `value` names its provider (`codex/gpt-…`), rather than being a model alone.
    pub fn names_provider(value: &str) -> bool {
        value.split_once('/').is_some_and(|(provider, _)| Provider::parse(provider).is_ok())
    }
    pub fn parse_wire(value: &str) -> Result<Self, String> {
        let (provider, model) = value.split_once('/').ok_or("Choose a provider-qualified model")?;
        if model.trim().is_empty() || model.chars().any(char::is_control) { return Err("A model ID cannot be empty or contain control characters".into()); }
        Ok(Self { provider: Provider::parse(provider)?, model: model.into() })
    }
}

/// The connected providers a model named without its provider can belong to: those whose catalogs
/// advertise it, or whose model sheets or id family (`claude-…`) know it. One provider settles
/// the name; two make it ambiguous.
pub fn providers_offering(catalogs: &[AccountModelCatalog], connected: &[Provider], model: &str) -> Vec<Provider> {
    connected.iter().copied().filter(|&provider| {
        catalogs.iter().any(|catalog| catalog.account.provider == provider && catalog.models.iter().any(|entry| entry.model == model && !entry.hidden))
            || crate::model_sheets::sheet_for(provider, model).is_some()
            || (provider == Provider::Claude && model.starts_with("claude-"))
    }).collect()
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ModelSelection {
    pub model: ModelKey,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reasoning_effort: Option<String>,
    pub catalog_revision: String,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "snake_case")]
pub enum ModelProfile { Implementation, General, Design, Review, Orchestrator }

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ModelCandidate {
    pub model: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reasoning_effort: Option<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
#[serde(tag = "mode", rename_all = "snake_case", deny_unknown_fields)]
pub enum RoleModelPolicy {
    #[default]
    NativeDefault,
    OrderedCandidates { candidates: Vec<ModelCandidate> },
}

pub type ModelProfiles = BTreeMap<Provider, BTreeMap<ModelProfile, RoleModelPolicy>>;

pub fn profiles_version(profiles: &ModelProfiles) -> String {
    use sha2::{Digest, Sha256};
    let bytes = serde_json::to_vec(profiles).expect("model profiles serialize");
    Sha256::digest(bytes).iter().take(8).map(|byte| format!("{byte:02x}")).collect()
}

pub fn validate_profiles(profiles: &ModelProfiles) -> Result<(), String> {
    for provider in profiles.values() {
        for policy in provider.values() {
            if let RoleModelPolicy::OrderedCandidates { candidates } = policy {
                if candidates.is_empty() || candidates.len() > 32 { return Err("A model profile has between 1 and 32 ordered candidates".into()); }
                let mut seen = std::collections::BTreeSet::new();
                for candidate in candidates {
                    if candidate.model.trim().is_empty() || candidate.model.len() > 512 || candidate.model.chars().any(char::is_control) { return Err("A model candidate needs a valid native model ID".into()); }
                    if candidate.reasoning_effort.as_ref().is_some_and(|effort| effort.is_empty() || effort.len() > 64 || effort.chars().any(char::is_control)) { return Err("A model candidate needs a valid native reasoning effort".into()); }
                    if !seen.insert((&candidate.model, &candidate.reasoning_effort)) { return Err("A model profile repeats the same candidate".into()); }
                }
            }
        }
    }
    Ok(())
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct CatalogModel {
    pub model: String,
    pub display_name: String,
    #[serde(default)]
    pub reasoning_efforts: Vec<String>,
    #[serde(default)]
    pub default_reasoning_effort: Option<String>,
    #[serde(default)]
    pub context_window: Option<u64>,
    #[serde(default)]
    pub input_modalities: Vec<String>,
    #[serde(default)]
    pub is_default: bool,
    #[serde(default)]
    pub hidden: bool,
}

/// Claude Code's alias for the model it recommends to the account, listed in its catalog beside
/// the others. Catalogs measured before the probe marked it carry it unmarked.
const CLAUDE_RECOMMENDED: &str = "default";

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct AccountModelCatalog {
    pub account: AccountKey,
    pub revision: String,
    pub models: Vec<CatalogModel>,
    #[serde(default)]
    pub native_default: Option<String>,
    pub measured_at: crate::Millis,
}

impl AccountModelCatalog {
    pub fn resolve(&self, candidate: &ModelCandidate) -> Result<ModelSelection, String> {
        let entry = self.models.iter().find(|entry| entry.model == candidate.model && !entry.hidden)
            .ok_or_else(|| format!("{} is not advertised by this account", candidate.model))?;
        if candidate.reasoning_effort.as_ref().is_some_and(|effort| !entry.reasoning_efforts.contains(effort)) {
            return Err(format!("{} does not advertise reasoning effort {}", candidate.model, candidate.reasoning_effort.as_deref().unwrap_or_default()));
        }
        Ok(ModelSelection {
            model: ModelKey { provider: self.account.provider, model: entry.model.clone() },
            reasoning_effort: candidate.reasoning_effort.clone().or_else(|| entry.default_reasoning_effort.clone()),
            catalog_revision: self.revision.clone(),
        })
    }

    pub fn select(&self, policy: &RoleModelPolicy) -> Result<ModelSelection, String> {
        match policy {
            RoleModelPolicy::NativeDefault => {
                let model = self.native_default.as_deref()
                    .or_else(|| self.models.iter().find(|entry| entry.is_default && !entry.hidden).map(|entry| entry.model.as_str()))
                    .or_else(|| (self.account.provider == Provider::Claude).then(|| self.models.iter()
                        .find(|entry| entry.model == CLAUDE_RECOMMENDED && !entry.hidden).map(|entry| entry.model.as_str())).flatten())
                    .ok_or_else(|| "Choose a model for this account in Settings: its native default is not known".to_owned())?;
                self.resolve(&ModelCandidate { model: model.into(), reasoning_effort: None })
            }
            RoleModelPolicy::OrderedCandidates { candidates } => candidates.iter().find_map(|candidate| self.resolve(candidate).ok())
                .ok_or_else(|| "None of the configured models is advertised with the requested effort".into()),
        }
    }

    pub fn validate(&self, selection: &ModelSelection) -> Result<(), String> {
        if selection.model.provider != self.account.provider { return Err("The model belongs to another provider".into()); }
        if selection.catalog_revision != self.revision { return Err("The model catalog changed: refresh the selection".into()); }
        self.resolve(&ModelCandidate { model: selection.model.model.clone(), reasoning_effort: selection.reasoning_effort.clone() }).map(drop)
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct TaskSelection {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub paid_account_grant: Option<AccountKey>,
    #[serde(default)]
    pub requested: Option<ModelKey>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub requested_reasoning_effort: Option<String>,
    #[serde(default)]
    pub effective: Option<ModelSelection>,
    pub profile: ModelProfile,
    pub allow_model_substitution: bool,
    #[serde(default)]
    pub substitution_was_edited: bool,
    #[serde(default)]
    pub account: Option<AccountKey>,
    /// The user chose `account`, for the request or by moving the task: no account of Alondra's
    /// choosing takes the task from it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub account_pinned: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub native_tool_denials: Option<Vec<String>>,
    /// The provider the task asked for first when none of its accounts could take it and the task runs elsewhere.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unavailable_provider: Option<Provider>,
}

impl TaskSelection {
    pub fn automatic(profile: ModelProfile) -> Self {
        Self { reason: None, paid_account_grant: None, requested: None, requested_reasoning_effort: None, effective: None, profile, allow_model_substitution: true, substitution_was_edited: false, account: None, account_pinned: false, native_tool_denials: None, unavailable_provider: None }
    }

    pub fn authorize_paid_account(&mut self, accounts: &[crate::accounts::AccountStatus]) {
        self.paid_account_grant = self.account.as_ref().filter(|key| accounts.iter().any(|account| account.provider == key.provider
            && account.id == key.account && account.billing == crate::accounts::AccountBilling::PayPerUse)).cloned();
    }

    pub fn request_model(&mut self, model: Option<ModelKey>) {
        if !self.substitution_was_edited { self.allow_model_substitution = model.is_none(); }
        self.requested = model;
        self.requested_reasoning_effort = None;
    }

    pub fn allows(&self, account: &AccountKey, model: &ModelKey) -> bool {
        account.provider == model.provider
            && self.account.as_ref().is_none_or(|pinned| pinned == account)
            && (self.allow_model_substitution || self.bound_model().is_none_or(|requested| requested == model))
    }

    fn bound_model(&self) -> Option<&ModelKey> {
        self.requested.as_ref().or_else(|| (!self.allow_model_substitution).then(|| self.effective.as_ref().map(|effective| &effective.model)).flatten())
    }

    /// Whether the user named the model by hand, or kept the one running with no substitute.
    pub fn model_chosen_by_hand(&self) -> bool {
        self.requested.is_some() || !self.allow_model_substitution
    }
}

/// One arm of an implementer trial: the model and effort its implementers run on.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct TrialArm {
    pub provider: Provider,
    pub model: String,
    #[serde(default)]
    pub reasoning_effort: String,
}

impl TrialArm {
    /// The selection an implementer of this arm runs with: its model at its effort, nothing else.
    pub fn selection(&self, intent: &TaskSelection) -> TaskSelection {
        TaskSelection {
            requested: Some(ModelKey { provider: self.provider, model: self.model.clone() }),
            requested_reasoning_effort: Some(self.reasoning_effort.clone()),
            allow_model_substitution: false,
            ..intent.clone()
        }
    }

    pub fn runs(&self, selection: &ModelSelection) -> bool {
        selection.model.provider == self.provider && selection.model.model == self.model
            && selection.reasoning_effort.as_deref() == Some(self.reasoning_effort.as_str())
    }
}

/// The trial the user configured: its arms take the tasks with approved specs in turn, up to `tasks`.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ImplementerTrial {
    pub tasks: u32,
    pub arms: Vec<TrialArm>,
}

impl ImplementerTrial {
    pub fn validate(&self) -> Result<(), String> {
        if self.arms.len() < 2 { return Err("An implementer trial has at least two arms".into()); }
        if self.tasks == 0 { return Err("An implementer trial takes at least one task".into()); }
        let mut models = std::collections::BTreeSet::new();
        for arm in &self.arms {
            if arm.model.trim().is_empty() || arm.model.len() > 512 || arm.model.chars().any(char::is_control) { return Err("Each arm of the implementer trial names a valid model".into()); }
            if arm.reasoning_effort.trim().is_empty() || arm.reasoning_effort.len() > 64 || arm.reasoning_effort.chars().any(char::is_control) { return Err("Each arm of the implementer trial names its reasoning effort".into()); }
            if !models.insert((arm.provider, arm.model.as_str())) { return Err("Each arm of the implementer trial names a different model".into()); }
        }
        Ok(())
    }
}


#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct SelectionDecision {
    pub account: AccountKey,
    pub selection: ModelSelection,
    pub reason: String,
    pub rejected_candidates: Vec<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct PendingTaskSelection {
    pub account: AccountKey,
    pub model: ModelSelection,
    pub reason: String,
}

/// Why the task could not move to `account`: shown on the task until its selection changes again.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct MoveRefused {
    pub account: AccountKey,
    pub reason: String,
}

pub fn resolve_selection(intent: &TaskSelection, profiles: &ModelProfiles, catalogs: &[AccountModelCatalog], eligible: &[AccountKey]) -> Result<SelectionDecision, Vec<String>> {
    let mut rejected = vec![];
    let accounts: Vec<_> = eligible.iter().filter(|key| intent.account.as_ref().is_none_or(|pinned| pinned == *key)).collect();
    if let Some(requested) = intent.bound_model() {
        let effort = intent.requested_reasoning_effort.clone().or_else(|| (!intent.allow_model_substitution && intent.requested.is_none())
            .then(|| intent.effective.as_ref().and_then(|effective| effective.reasoning_effort.clone())).flatten());
        for account in &accounts {
            if account.provider != requested.provider { continue; }
            let Some(catalog) = catalogs.iter().find(|catalog| catalog.account == **account) else {
                rejected.push(format!("{}: model catalog is not available", account.wire_id())); continue;
            };
            match catalog.resolve(&ModelCandidate { model: requested.model.clone(), reasoning_effort: effort.clone() }) {
                Ok(selection) => return Ok(SelectionDecision { account: (*account).clone(), selection, reason: "Requested model on the first compatible account".into(), rejected_candidates: rejected }),
                Err(why) => rejected.push(format!("{}: {why}", account.wire_id())),
            }
        }
        if !intent.allow_model_substitution {
            rejected.push("The requested model cannot continue and model substitution is off".into());
            return Err(rejected);
        }
    }
    for account in accounts {
        let Some(catalog) = catalogs.iter().find(|catalog| catalog.account == *account) else {
            rejected.push(format!("{}: model catalog is not available", account.wire_id())); continue;
        };
        let policy = profiles.get(&account.provider).and_then(|profiles| profiles.get(&intent.profile)).cloned().unwrap_or_default();
        match catalog.select(&policy) {
            Ok(selection) => return Ok(SelectionDecision { account: account.clone(), selection,
                reason: if intent.requested.is_some() { "Requested model unavailable; authorized model substitution" } else { "Task profile on the first compatible account" }.into(), rejected_candidates: rejected }),
            Err(why) => rejected.push(format!("{}: {why}", account.wire_id())),
        }
    }
    if accounts_are_empty(eligible, intent) { rejected.push("No eligible account satisfies this task's account selection".into()); }
    Err(rejected)
}

fn accounts_are_empty(eligible: &[AccountKey], intent: &TaskSelection) -> bool {
    !eligible.iter().any(|account| intent.account.as_ref().is_none_or(|pinned| pinned == account))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn catalog() -> AccountModelCatalog {
        AccountModelCatalog { account: AccountKey::native(Provider::Codex), revision: "catalog".into(), native_default: Some("only-model".into()), measured_at: 1,
            models: vec![CatalogModel { model: "only-model".into(), display_name: "Only model".into(), reasoning_efforts: vec!["high".into()], default_reasoning_effort: Some("high".into()), context_window: Some(1000), input_modalities: vec!["text".into()], is_default: true, hidden: false }] }
    }

    fn advertising(provider: Provider, models: &[&str]) -> AccountModelCatalog {
        let mut advertised = catalog();
        advertised.account = AccountKey::native(provider);
        advertised.models = models.iter().map(|model| CatalogModel { model: (*model).into(), ..catalog().models.remove(0) }).collect();
        advertised
    }

    // spec: antigravity-sessions/models/shared-model-name-is-ambiguous [unit]
    #[test]
    fn a_model_without_provider_belongs_to_the_one_connected_provider_that_knows_it() {
        let both = [Provider::Claude, Provider::Codex];
        let catalogs = [advertising(Provider::Claude, &["opus", "shared"]), advertising(Provider::Codex, &["gpt-6", "shared"])];
        assert_eq!(providers_offering(&catalogs, &both, "opus"), [Provider::Claude]);
        assert_eq!(providers_offering(&catalogs, &both, "claude-opus-5-5"), [Provider::Claude]);
        assert_eq!(providers_offering(&catalogs, &both, "claude-3-haiku"), [Provider::Claude]);
        assert_eq!(providers_offering(&catalogs, &both, "gpt-6"), [Provider::Codex]);
        assert_eq!(providers_offering(&[], &both, "gpt-6-astra"), [Provider::Codex], "a model sheet places a model before any catalog is read");
        assert_eq!(providers_offering(&catalogs, &both, "shared"), both, "only a name in two catalogs is ambiguous");
        assert!(providers_offering(&catalogs, &both, "nonsense").is_empty());
        assert!(providers_offering(&catalogs, &[Provider::Codex], "opus").is_empty(), "a provider that is not connected offers nothing");
        let with_antigravity = [Provider::Claude, Provider::Codex, Provider::Antigravity];
        let catalogs = [advertising(Provider::Claude, &["opus"]), advertising(Provider::Antigravity, &["opus", "gemini-4"])];
        assert_eq!(providers_offering(&catalogs, &with_antigravity, "opus"), [Provider::Claude, Provider::Antigravity], "Antigravity's catalog makes a name it shares ambiguous");
        assert_eq!(providers_offering(&catalogs, &with_antigravity, "gemini-4"), [Provider::Antigravity], "and places a model only it offers");
    }

    #[test]
    fn a_codex_only_native_default_does_not_require_a_suggested_preset() {
        let selected = catalog().select(&RoleModelPolicy::NativeDefault).unwrap();
        assert_eq!(selected.model, ModelKey { provider: Provider::Codex, model: "only-model".into() });
        assert_eq!(selected.reasoning_effort.as_deref(), Some("high"));
    }

    #[test]
    fn explicit_model_and_effort_take_precedence_over_the_first_accounts_profile() {
        let codex = catalog();
        let mut claude = codex.clone();
        claude.account = AccountKey::native(Provider::Claude);
        claude.models[0].model = "other-native-model".into();
        claude.native_default = Some("other-native-model".into());
        let mut intent = TaskSelection::automatic(ModelProfile::Implementation);
        intent.request_model(Some(ModelKey { provider: Provider::Codex, model: "only-model".into() }));
        intent.requested_reasoning_effort = Some("high".into());
        intent.allow_model_substitution = true;
        let decision = resolve_selection(&intent, &ModelProfiles::new(), &[claude.clone(), codex.clone()], &[claude.account.clone(), codex.account.clone()]).unwrap();
        assert_eq!(decision.account, codex.account);
        assert_eq!(decision.selection.reasoning_effort.as_deref(), Some("high"));
        let decision = resolve_selection(&intent, &ModelProfiles::new(), &[claude.clone()], &[claude.account.clone()]).unwrap();
        assert_eq!(decision.account, claude.account);
        assert!(decision.reason.contains("authorized"));
        assert_eq!(intent.requested.as_ref().unwrap().provider, Provider::Codex);
        assert_eq!(intent.requested_reasoning_effort.as_deref(), Some("high"));
    }

    #[test]
    fn substitution_does_not_override_a_pinned_account_or_fabricate_a_default() {
        let mut offered = catalog();
        let mut intent = TaskSelection::automatic(ModelProfile::Review);
        intent.account = Some(AccountKey::native(Provider::Claude));
        assert!(resolve_selection(&intent, &ModelProfiles::new(), &[offered.clone()], &[offered.account.clone()]).is_err());
        intent.account = None;
        offered.native_default = None;
        offered.models[0].is_default = false;
        assert!(resolve_selection(&intent, &ModelProfiles::new(), &[offered.clone()], &[offered.account.clone()]).unwrap_err()[0].contains("default is not known"));
        let key = ModelKey::parse_wire("codex/vendor/model").unwrap();
        assert_eq!(key.model, "vendor/model");
        assert_eq!(key.wire_id(), "codex/vendor/model");
        assert!(ModelKey::parse_wire("codex/").is_err());
    }

    #[test]
    fn a_task_without_model_starts_on_claudes_recommended_model_when_its_catalog_marks_no_default() {
        let measured = AccountModelCatalog { account: AccountKey::native(Provider::Claude), revision: "measured".into(), native_default: None, measured_at: 1,
            models: ["default", "opus", "sonnet"].into_iter().map(|model| CatalogModel { model: model.into(), display_name: model.into(), reasoning_efforts: vec!["high".into()],
                default_reasoning_effort: None, context_window: None, input_modalities: vec![], is_default: false, hidden: false }).collect() };
        let intent = TaskSelection::automatic(ModelProfile::Implementation);
        let decision = resolve_selection(&intent, &ModelProfiles::new(), std::slice::from_ref(&measured), std::slice::from_ref(&measured.account)).unwrap();
        assert_eq!(decision.selection.model, ModelKey { provider: Provider::Claude, model: "default".into() });
        let profiles = ModelProfiles::from([(Provider::Claude, BTreeMap::from([(ModelProfile::Implementation,
            RoleModelPolicy::OrderedCandidates { candidates: vec![ModelCandidate { model: "sonnet".into(), reasoning_effort: None }] })]))]);
        let decision = resolve_selection(&intent, &profiles, std::slice::from_ref(&measured), std::slice::from_ref(&measured.account)).unwrap();
        assert_eq!(decision.selection.model.model, "sonnet", "the task kind's profile still comes before the native default");
        let mut codex = measured.clone();
        codex.account = AccountKey::native(Provider::Codex);
        assert!(codex.select(&RoleModelPolicy::NativeDefault).is_err(), "only Claude names its recommended model `default`");
    }

    #[test]
    fn a_catalog_never_substitutes_an_unavailable_explicit_model_or_effort() {
        let catalog = catalog();
        assert!(catalog.resolve(&ModelCandidate { model: "opus".into(), reasoning_effort: None }).is_err());
        assert!(catalog.resolve(&ModelCandidate { model: "only-model".into(), reasoning_effort: Some("medium".into()) }).is_err());
        let mut selected = catalog.select(&RoleModelPolicy::NativeDefault).unwrap();
        selected.model.provider = Provider::Claude;
        assert!(catalog.validate(&selected).is_err());
    }

    #[test]
    fn explicit_substitution_choice_survives_model_picker_changes() {
        let mut task = TaskSelection::automatic(ModelProfile::Design);
        let codex = ModelKey { provider: Provider::Codex, model: "only-model".into() };
        task.request_model(Some(codex.clone()));
        assert!(!task.allow_model_substitution);
        assert!(task.allows(&AccountKey::native(Provider::Codex), &codex));
        assert!(!task.allows(&AccountKey::native(Provider::Claude), &ModelKey { provider: Provider::Claude, model: "opus".into() }));
        task.substitution_was_edited = true;
        task.allow_model_substitution = true;
        task.request_model(None);
        task.request_model(Some(codex));
        assert!(task.allow_model_substitution);
    }

    #[test]
    fn automatic_without_substitution_binds_the_first_effective_model_across_accounts() {
        let first = catalog();
        let mut intent = TaskSelection::automatic(ModelProfile::Implementation);
        intent.allow_model_substitution = false;
        intent.substitution_was_edited = true;
        intent.effective = Some(first.select(&RoleModelPolicy::NativeDefault).unwrap());
        let mut second = first.clone();
        second.account.account = crate::accounts::AccountId::parse("work").unwrap();
        second.models[0].model = "other-native-model".into();
        second.native_default = Some("other-native-model".into());
        assert!(resolve_selection(&intent, &Default::default(), &[second.clone()], &[second.account.clone()]).is_err());
        assert!(!intent.allows(&second.account, &ModelKey { provider: Provider::Codex, model: "other-native-model".into() }));
        second.models.push(first.models[0].clone());
        let selected = resolve_selection(&intent, &Default::default(), &[second.clone()], &[second.account.clone()]).unwrap();
        assert_eq!(selected.selection.model, intent.effective.as_ref().unwrap().model);
        assert_eq!(selected.selection.reasoning_effort, intent.effective.as_ref().unwrap().reasoning_effort);
        assert!(intent.requested.is_none());
    }
}
