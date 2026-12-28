// implements: task-flow
//! Schedule v2 presentation and trusted draft materialization. The launcher is P4.
use alondra_engine_ports::Runtime;
use crate::domain_store::{StoreError, TransportIdentity};
use alondra_domain_model as d;
use alondra_core::options::{self, Choice, OptionsFile};
use alondra_core::now_millis;
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::Path;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ScheduleDraft {
    title: String,
    text: String,
    project: Option<String>,
    #[serde(default)]
    options: BTreeMap<String, Choice>,
    #[serde(default)]
    disallowed_tools: Vec<String>,
    frequency: d::ScheduleFrequency,
    hour: u8,
    minute: u8,
    weekday: Option<u8>,
    interval: Option<u32>,
    start_at: Option<i64>,
    #[serde(default = "enabled_default")]
    enabled: bool,
    #[serde(default)]
    revision: i64,
}

fn enabled_default() -> bool { true }

pub(crate) fn validate_orchestrator_options(body: Option<&Value>) -> Result<(), d::DomainError> {
    let option = |id: &str| body.and_then(|body| body.get("options")).and_then(|options| options.get(id));
    if option(options::PR).is_some() {
        return Err(d::DomainError::new("forbidden", "Only the user chooses how a schedule's work merges: leave pr out and it follows the user's setting for the project"));
    }
    if let Some(account) = option("account")
        && account.as_str() != Some("auto")
    {
        return Err(d::DomainError::new("forbidden", "An orchestrator-created schedule uses Automatic accounts; a user may choose an account in Schedules"));
    }
    Ok(())
}

fn error(code: &str, message: &str) -> Value {
    let status = match code {
        "forbidden" => 403,
        "not_found" => 404,
        "invalid_input" => 422,
        "launch_unavailable" => 503,
        "storage_unavailable" => 500,
        _ => 409,
    };
    json!({"status":status,"body":d::DomainError::new(code, message)})
}

fn store_error(error_value: StoreError) -> Value {
    match error_value {
        StoreError::Domain(value) => error(&value.code, &value.message),
        StoreError::Storage(_) => error("storage_unavailable", "domain transaction could not be completed"),
    }
}

pub use alondra_engine_ports::schedule_routes::{approved_mutation_path, approved_read_path};
use alondra_engine_ports::schedule_routes::schedule_path;

fn visible(state: &d::DomainState, schedule: &d::Schedule) -> Value {
    let latest = state.schedule.runs.values()
        .filter(|run| run.schedule_id == schedule.id)
        .max_by_key(|run| run.claim_revision.unwrap_or(0));
    let status = latest.map_or("never_run", |run| match run.state {
        d::ScheduleRunState::Launching => "launching",
        d::ScheduleRunState::Sent => "sent",
        d::ScheduleRunState::Failed => "failed",
        d::ScheduleRunState::Interrupted => "interrupted",
    });
    let mut value = serde_json::to_value(schedule).expect("validated Schedule serializes");
    value["status"] = json!(status);
    value["last_run"] = json!(latest.and_then(|run| run.finished_at));
    value["last_request"] = json!(latest.and_then(|run| run.request_id.as_ref()));
    value["last_error"] = json!(latest.and_then(|run| run.error.as_ref()));
    value["last_run_id"] = json!(latest.map(|run| &run.id));
    value
}

pub fn read(domain: &dyn Runtime, path: &str) -> Value {
    let state = domain.state();
    let body = if path == "/schedules" {
        let schedules: Vec<_> = state.schedule.schedules.values()
            .filter(|schedule| schedule.deleted_at.is_none())
            .map(|schedule| visible(&state, schedule)).collect();
        json!({"protocol_version":d::PROTOCOL_VERSION,"data_epoch":state.data_epoch,
            "revision":state.revision,"schedules":schedules})
    } else if let Some((schedule_id, None)) = schedule_path(path) {
        let Some(schedule) = state.schedule.schedules.get(&d::ScheduleId(schedule_id.into()))
            .filter(|schedule| schedule.deleted_at.is_none()) else {
            return error("not_found", "Schedule does not exist");
        };
        json!({"protocol_version":d::PROTOCOL_VERSION,"data_epoch":state.data_epoch,
            "revision":state.revision,"schedule":visible(&state, schedule)})
    } else {
        return error("invalid_input", "invalid Schedule read path");
    };
    json!({"status":200,"body":body})
}

fn old_frequency(frequency: d::ScheduleFrequency) -> crate::schedules::Frequency {
    match frequency {
        d::ScheduleFrequency::Daily => crate::schedules::Frequency::Daily,
        d::ScheduleFrequency::Weekly => crate::schedules::Frequency::Weekly,
        d::ScheduleFrequency::EveryHours => crate::schedules::Frequency::EveryHours,
        d::ScheduleFrequency::EveryDays => crate::schedules::Frequency::EveryDays,
        d::ScheduleFrequency::EveryMonths => crate::schedules::Frequency::EveryMonths,
        d::ScheduleFrequency::Once => crate::schedules::Frequency::Once,
    }
}

impl ScheduleDraft {
    fn materialize(mut self, domain: &dyn Runtime, home: &Path, schedule_id: d::ScheduleId, revision: i64, verified_user: bool) -> Result<d::Schedule, String> {
        let file = alondra_daemon_engine_model::options::options_at(home).map_err(|error| error.to_string())?;
        let resolved = file.resolve(self.project.as_deref(), &self.options)?;
        alondra_engine_kernel_api::launches::validate_request_selection(domain, &resolved).map_err(|error| error.message)?;
        alondra_engine_kernel_api::launches::validate_native_requirements(resolved.selection.as_ref(), &self.disallowed_tools).map_err(|error| error.message)?;
        let explicit_account = matches!(self.options.get("account"), Some(Choice::Value(account)) if account != "auto");
        let selected = explicit_account.then(|| resolved.account_key()).flatten();
        if let Some(account) = &selected { self.options.insert("account".into(), Choice::Value(account.wire_id())); }
        let paid_account_grant = selected.filter(|key| verified_user && (
            file.accounts.find(key.provider, key.account.as_str()).is_some_and(|account| account.billing == alondra_core::accounts::AccountBilling::PayPerUse)
            || domain.read().state().accounts.iter().any(|account| account.provider == key.provider && account.id == key.account && account.billing == alondra_core::accounts::AccountBilling::PayPerUse)));
        let root = file.projects_root(&alondra_daemon_engine_model::options::user_home());
        if let Some(project) = self.project.as_deref() {
            if !options::projects(&root).iter().any(|(name, _)| name == project) {
                return Err("project must be one of the available project folders".into());
            }
        } else if !root.is_dir() {
            return Err("projects directory does not exist".into());
        }
        let now = now_millis();
        if self.frequency == d::ScheduleFrequency::Once && self.enabled
            && self.start_at.is_some_and(|at| at <= now) {
            return Err("one-time date must be in the future".into());
        }
        let mut schedule = d::Schedule {
            id: schedule_id,
            title: self.title.trim().into(),
            text: self.text.trim().into(),
            project: self.project,
            options: self.options,
            paid_account_grant,
            disallowed_tools: self.disallowed_tools,
            frequency: self.frequency,
            hour: self.hour,
            minute: self.minute,
            weekday: self.weekday,
            interval: self.interval,
            start_at: self.start_at,
            enabled: self.enabled,
            next_run: None,
            revision,
            deleted_at: None,
        };
        schedule.validate().map_err(|error| error.message)?;
        schedule.next_run = schedule.enabled.then(|| crate::schedules::next_after(
            old_frequency(schedule.frequency), schedule.hour, schedule.minute, schedule.weekday,
            schedule.interval, schedule.start_at, now,
        )).flatten();
        schedule.validate().map_err(|error| error.message)?;
        Ok(schedule)
    }
}

pub fn encrypted_mutation(
    domain: &dyn Runtime, home: &Path, sender: &str,
    method: &str, path: &str, body: Option<&Value>,
    identity: TransportIdentity<'_>, authorize: impl Fn() -> anyhow::Result<()>,
) -> Value {
    if sender != identity.0 {
        return error("invalid_input", "invalid Schedule operation");
    }
    mutation(domain, home, method, path, body, Some(identity), authorize)
}

/// One Schedule write for a verified user device. The relay supplies a
/// transport identity whose receipt replays a retry; a loopback request has
/// none, so its retry is a new command like any local HTTP call.
pub fn mutation(
    domain: &dyn Runtime, home: &Path,
    method: &str, path: &str, body: Option<&Value>,
    identity: Option<TransportIdentity<'_>>, authorize: impl Fn() -> anyhow::Result<()>,
) -> Value {
    mutation_with_source(domain, home, method, path, body, identity, authorize, true)
}

pub fn orchestrator_mutation(
    domain: &dyn Runtime, home: &Path,
    method: &str, path: &str, body: Option<&Value>,
    identity: Option<TransportIdentity<'_>>, authorize: impl Fn() -> anyhow::Result<()>,
) -> Value {
    if let Err(refused) = validate_orchestrator_options(body) { return error(&refused.code, &refused.message); }
    mutation_with_source(domain, home, method, path, body, identity, authorize, false)
}

#[allow(clippy::too_many_arguments)]
fn mutation_with_source(
    domain: &dyn Runtime, home: &Path,
    method: &str, path: &str, body: Option<&Value>,
    identity: Option<TransportIdentity<'_>>, authorize: impl Fn() -> anyhow::Result<()>, verified_user: bool,
) -> Value {
    if !approved_mutation_path(method, path, body.is_some()) {
        return error("invalid_input", "invalid Schedule operation");
    }
    let receipt = |domain: &dyn Runtime| match identity {
        Some(identity) => domain.transport_receipt(identity, &mut || {
            authorize().map_err(|_| d::DomainError::new("forbidden", "device approval was revoked").into())
        }),
        None => Ok(None),
    };
    if method == "POST" && path.ends_with("/runs") {
        let prior = match receipt(domain) {
            Ok(prior) => prior,
            Err(error_value) => return store_error(error_value),
        };
        if let Some(outcome) = prior { return run_response(&outcome); }
        let state = domain.state();
        let (schedule_id, _) = schedule_path(path).expect("approved Schedule path");
        let Some(schedule) = state.schedule.schedules.get(&d::ScheduleId(schedule_id.into()))
            .filter(|schedule| schedule.deleted_at.is_none()) else {
            return error("not_found", "Schedule does not exist");
        };
        let now = now_millis();
        let envelope = d::CommandEnvelope {
            protocol_version: d::PROTOCOL_VERSION,
            data_epoch: state.data_epoch.clone(),
            command_id: format!("schedule-{}", alondra_foundation::random_hex(16)).into(),
            expected_revision: state.revision,
            command: d::Command::ClaimScheduleRun {
                schedule_id: schedule.id.clone(),
                run_id: format!("run-{}", alondra_foundation::random_hex(16)).into(),
                origin: d::ScheduleRunOrigin::Manual,
                now,
                next_after_now: crate::domain_schedule_runner::next_after(schedule, now),
                expected_schedule_revision: Some(schedule.revision),
            },
        };
        let outcome = match domain.execute(&d::Actor::System, &envelope, identity, || {
            authorize().map_err(|_| d::DomainError::new("forbidden", "device approval was revoked").into())
        }) {
            Ok(outcome) => outcome,
            Err(error_value) => return store_error(error_value),
        };
        return run_response(&outcome);
    }
    let prior = match receipt(domain) {
        Ok(prior) => prior,
        Err(error_value) => return store_error(error_value),
    };
    if let Some(outcome) = prior {
        return mutation_response(method, path, body, &outcome);
    }
    let state = domain.state();
    let command = if method == "DELETE" {
        let (schedule_id, _) = schedule_path(path).expect("approved Schedule path");
        let schedule_id = d::ScheduleId(schedule_id.into());
        let expected_schedule_revision =
            state.schedule.schedules.get(&schedule_id).map(|schedule| schedule.revision);
        d::Command::DeleteSchedule {
            schedule_id, deleted_at: now_millis(), expected_schedule_revision,
        }
    } else {
        let draft: ScheduleDraft = match body.cloned().and_then(|body| serde_json::from_value(body).ok()) {
            Some(draft) => draft,
            None => return error("invalid_input", "invalid Schedule draft"),
        };
        if method == "POST" {
            let revision = 1;
            let schedule = match draft.materialize(domain, home, alondra_foundation::random_hex(16).into(), revision, verified_user) {
                Ok(schedule) => schedule,
                Err(message) => return error("invalid_input", &message),
            };
            d::Command::CreateSchedule { schedule }
        } else {
            let (schedule_id, _) = schedule_path(path).expect("approved Schedule path");
            let revision = match draft.revision.checked_add(1) {
                Some(revision) if revision > 1 => revision,
                _ => return error("invalid_input", "positive Schedule revision required"),
            };
            let schedule = match draft.materialize(domain, home, schedule_id.into(), revision, verified_user) {
                Ok(schedule) => schedule,
                Err(message) => return error("invalid_input", &message),
            };
            d::Command::UpdateSchedule { schedule }
        }
    };
    if let d::Command::CreateSchedule { schedule } | d::Command::UpdateSchedule { schedule } = &command
        && let Some(refusal) = untrusted_project(domain, home, schedule)
    {
        return refusal;
    }
    let envelope = d::CommandEnvelope {
        protocol_version: d::PROTOCOL_VERSION,
        data_epoch: state.data_epoch.clone(),
        command_id: format!("schedule-{}", alondra_foundation::random_hex(16)).into(),
        expected_revision: state.revision,
        command,
    };
    let outcome = match domain.execute(&d::Actor::System, &envelope, identity, || {
        authorize().map_err(|_| d::DomainError::new("forbidden", "device approval was revoked").into())
    }) {
        Ok(outcome) => outcome,
        Err(error_value) => return store_error(error_value),
    };
    mutation_response(method, path, body, &outcome)
}

/// An enabled Schedule would launch where Claude Code refuses to start, so it is not saved.
fn untrusted_project(domain: &dyn Runtime, home: &Path, schedule: &d::Schedule) -> Option<Value> {
    if !schedule.enabled {
        return None;
    }
    let root = alondra_daemon_engine_model::options::options_at(home).ok()?.projects_root(&alondra_daemon_engine_model::options::user_home());
    let folder = schedule.project.as_deref().map_or(root.clone(), |project| root.join(project));
    let repository = domain.ports().accounts().ensure_trusted(None, &folder, Some(&root))?;
    Some(error("untrusted_project", &alondra_daemon_engine_model::claude_trust::instructions(&repository)))
}

fn run_response(outcome: &d::CommandOutcome) -> Value {
    json!({"status":202,"body":{"ok":true,"run_id":outcome.created_ids.first()}})
}

fn mutation_response(method: &str, path: &str, body: Option<&Value>, outcome: &d::CommandOutcome) -> Value {
    let body = if method == "POST" {
        json!({"id":outcome.created_ids.first(),"revision":1})
    } else if method == "PUT" {
        let (schedule_id, _) = schedule_path(path).expect("approved Schedule path");
        let revision = body.and_then(|draft| draft.get("revision")).and_then(Value::as_i64)
            .and_then(|revision| revision.checked_add(1));
        json!({"id":schedule_id,"revision":revision})
    } else {
        json!({"ok":true})
    };
    json!({"status":if method == "POST" {201} else {200},"body":body})
}

#[cfg(test)]
#[cfg(not(feature = "whole-engine"))]
mod tests {
    use super::*;
    use std::fs;

    struct Fixture { root: crate::test_support::Directory, home: std::path::PathBuf, domain: std::sync::Arc<crate::domain_runtime::DomainRuntime> }
    impl Fixture {
        fn new() -> Self {
            let root = crate::test_support::Directory::new();
            let home = root.join("alondra");
            let projects = root.join("projects");
            fs::create_dir_all(&home).unwrap();
            fs::create_dir(&projects).unwrap();
            fs::write(options::path_in(&home), format!("projects_root = {:?}\n", projects.to_str().unwrap())).unwrap();
            let domain = std::sync::Arc::new(crate::model_fixture::open(&home).unwrap());
            Self { root, home, domain }
        }
        fn draft() -> Value {
            json!({"title":"Review","text":"Review project","project":null,
                "options":{},"disallowed_tools":["Bash"],"frequency":"daily",
                "hour":9,"minute":0,"weekday":null,"interval":null,
                "start_at":null,"enabled":true,"revision":0})
        }
    }
    impl Drop for Fixture {
        fn drop(&mut self) { fs::remove_dir_all(&self.root).unwrap(); }
    }

    /// The repository is inside the projects folder, so saving the Schedule trusts it in Claude
    /// Code; when that trust cannot be saved, neither is the Schedule.
    #[test]
    fn a_schedule_is_saved_only_once_claude_code_trusts_its_repository() {
        let fixture = Fixture::new();
        fs::create_dir_all(fixture.root.join("projects/Parcel/.git")).unwrap();
        let parcel = fixture.root.join("projects/Parcel").canonicalize().unwrap();
        let accounts = alondra_engine_doubles::accounts::of(fixture.domain.ports());
        accounts.set_trust(None, &[(&parcel, false)]);
        let accepted = || accounts.trusts(None, &parcel);
        let mut draft = Fixture::draft();
        draft["project"] = json!("Parcel");
        let create = || mutation(&*fixture.domain, &fixture.home, "POST", "/schedules", Some(&draft), None, || Ok(()));
        accounts.refuse_trust_saves(true);
        let refused = create();
        assert_eq!(refused["body"]["code"], "untrusted_project");
        assert!(refused["body"]["message"].as_str().unwrap().contains(parcel.to_str().unwrap()));
        assert!(fixture.domain.state().unwrap().schedule.schedules.is_empty());
        assert!(!accepted());

        accounts.refuse_trust_saves(false);
        assert_eq!(create()["status"], 201);
        assert!(accepted());
    }

    fn with_merge_settings(general: &str, project: &str) -> Fixture {
        let fixture = Fixture::new();
        fs::create_dir_all(fixture.root.join("projects/Parcel/.git")).unwrap();
        let path = options::path_in(&fixture.home);
        let mut file = fs::read_to_string(&path).unwrap();
        file.push_str(&format!("[defaults]\npr = \"{general}\"\n[projects.Parcel]\ndefaults = {{ pr = \"{project}\" }}\n"));
        fs::write(&path, file).unwrap();
        fixture
    }

    fn parcel_draft(pr: Option<&str>, revision: i64) -> Value {
        let mut draft = Fixture::draft();
        draft["project"] = json!("Parcel");
        draft["revision"] = json!(revision);
        if let Some(pr) = pr { draft["options"] = json!({"pr": pr}); }
        draft
    }

    impl Fixture {
        fn by_user(&self, method: &str, path: &str, draft: &Value) -> Value {
            mutation(&*self.domain, &self.home, method, path, Some(draft), None, || Ok(()))
        }
        fn by_orchestrator(&self, method: &str, path: &str, draft: &Value) -> Value {
            orchestrator_mutation(&*self.domain, &self.home, method, path, Some(draft), None, || Ok(()))
        }
        fn stored(&self, answer: &Value) -> d::Schedule {
            let id = d::ScheduleId(answer["body"]["id"].as_str().unwrap().into());
            self.domain.state().unwrap().schedule.schedules[&id].clone()
        }
        fn run_merge(&self, schedule: &d::Schedule) -> &'static str {
            let file = alondra_daemon_engine_model::options::options_at(&self.home).unwrap();
            let definition = d::ScheduleDefinitionSnapshot {
                title: schedule.title.clone(), text: schedule.text.clone(), project: schedule.project.clone(),
                options: schedule.options.clone(), paid_account_grant: None, disallowed_tools: schedule.disallowed_tools.clone(),
            };
            let intent = crate::domain_schedule_runner::prepare_intent(&schedule.id, &"run".into(), &definition, &file, &self.root.join("projects")).unwrap();
            let resolved: options::Resolved = serde_json::from_str(&intent.options_json).unwrap();
            if resolved.auto_merge { options::AUTO_MERGE } else { options::REVIEW }
        }
    }

    // spec: merged-delivery/schedule-merge/created-schedule-follows-the-setting [unit]
    #[test]
    fn a_schedule_the_orchestrator_creates_follows_the_users_merge_setting() {
        for (general, project) in [(options::REVIEW, options::AUTO_MERGE), (options::AUTO_MERGE, options::REVIEW)] {
            let fixture = with_merge_settings(general, project);
            let draft = parcel_draft(None, 0);
            let created = fixture.by_orchestrator("POST", "/schedules", &draft);
            assert_eq!(created["status"], 201);
            let schedule = fixture.stored(&created);
            assert_eq!(fixture.run_merge(&schedule), project, "the orchestrator's schedule");
            assert!(!schedule.options.contains_key(options::PR));
            let users = fixture.by_user("POST", "/schedules", &draft);
            assert_eq!(users["status"], 201);
            assert_eq!(fixture.run_merge(&fixture.stored(&users)), project, "the user's own schedule");
        }
    }

    // spec: merged-delivery/schedule-merge/edited-schedule-follows-the-setting [unit]
    #[test]
    fn a_schedule_the_orchestrator_edits_follows_the_users_merge_setting() {
        for (project, before) in [(options::AUTO_MERGE, options::REVIEW), (options::REVIEW, options::AUTO_MERGE)] {
            let fixture = with_merge_settings(before, project);
            let created = fixture.by_user("POST", "/schedules", &parcel_draft(Some(before), 0));
            assert_eq!(fixture.run_merge(&fixture.stored(&created)), before);
            let path = format!("/schedules/{}", created["body"]["id"].as_str().unwrap());
            let edited = fixture.by_orchestrator("PUT", &path, &parcel_draft(None, 1));
            assert_eq!(edited["status"], 200);
            let schedule = fixture.stored(&edited);
            assert_eq!(schedule.revision, 2);
            assert_eq!(fixture.run_merge(&schedule), project);
            assert!(!schedule.options.contains_key(options::PR));
        }
    }

    // spec: merged-delivery/schedule-merge/explicit-choice-is-refused [unit]
    #[test]
    fn a_merge_choice_the_orchestrator_names_for_a_schedule_is_refused() {
        let values = [options::AUTO_MERGE, options::REVIEW];
        for (project, asked) in values.into_iter().flat_map(|project| values.map(|asked| (project, asked))) {
            let fixture = with_merge_settings(options::REVIEW, project);
            let created = fixture.by_user("POST", "/schedules", &parcel_draft(None, 0));
            let path = format!("/schedules/{}", created["body"]["id"].as_str().unwrap());
            let before = fixture.domain.state().unwrap().schedule.schedules.clone();
            for (method, path, revision) in [("POST", "/schedules", 0), ("PUT", path.as_str(), 1)] {
                let refused = fixture.by_orchestrator(method, path, &parcel_draft(Some(asked), revision));
                assert_eq!((&refused["status"], &refused["body"]["code"]), (&json!(403), &json!("forbidden")), "{method} {asked} with {project}");
                assert!(refused["body"]["message"].as_str().unwrap().contains("leave pr out"));
            }
            assert_eq!(fixture.domain.state().unwrap().schedule.schedules, before);
        }
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn encrypted_crud_and_manual_run_replay_original_receipts() {
        let fixture = Fixture::new();
        let _sdk = crate::model_fixture::SdkLaunches::enable(&fixture.domain, &fixture.home);
        let draft = Fixture::draft();
        let digest = [7u8; 32];
        let create = || encrypted_mutation(&*fixture.domain, &fixture.home, "phone",
            "POST", "/schedules", Some(&draft), ("phone", "create", &digest), || Ok(()));
        let first = create();
        assert_eq!(first["status"], 201);
        let schedule_id = first["body"]["id"].as_str().unwrap();
        assert_eq!(first["body"]["revision"], 1);
        let initial_revision = fixture.domain.state().unwrap().revision;
        let options_path = options::path_in(&fixture.home);
        let original_options = fs::read(&options_path).unwrap();
        fs::write(&options_path, "invalid = [").unwrap();
        assert_eq!(create(), first);
        fs::write(&options_path, original_options).unwrap();
        assert_eq!(fixture.domain.state().unwrap().revision, initial_revision);
        let conflict = encrypted_mutation(&*fixture.domain, &fixture.home, "phone",
            "POST", "/schedules", Some(&draft), ("phone", "create", &[6u8;32]), || Ok(()));
        assert_eq!(conflict["body"]["code"], "idempotency_conflict");
        let path = format!("/schedules/{schedule_id}");
        let run_path = format!("{path}/runs");
        let run = encrypted_mutation(&*fixture.domain, &fixture.home, "phone",
            "POST", &run_path, None, ("phone", "run", &[8u8;32]), || Ok(()));
        assert_eq!(run["status"], 202);
        let run_id = run["body"]["run_id"].as_str().unwrap();
        assert_eq!(encrypted_mutation(&*fixture.domain, &fixture.home, "phone",
            "POST", &run_path, None, ("phone", "run", &[8u8;32]), || Ok(())), run);
        assert_eq!(fixture.domain.state().unwrap().schedule.runs.len(), 1);
        let detail = read(&*fixture.domain, &path);
        assert_eq!(detail["body"]["schedule"]["status"], "launching");
        assert_eq!(detail["body"]["schedule"]["revision"], 2);
        crate::domain_schedule_runner::run_cycle(&*fixture.domain, &fixture.home, false).await.unwrap();
        let finished = fixture.domain.state().unwrap();
        assert_eq!(finished.schedule.runs[&d::ScheduleRunId(run_id.into())].state, d::ScheduleRunState::Sent);
        assert_eq!(read(&*fixture.domain, &path)["body"]["schedule"]["status"], "sent");
        let mut update = draft.clone();
        update["revision"] = json!(3);
        update["title"] = json!("Updated review");
        let changed = encrypted_mutation(&*fixture.domain, &fixture.home, "phone", "PUT",
            &path, Some(&update), ("phone", "update", &[9u8;32]), || Ok(()));
        assert_eq!(changed["status"], 200);
        assert_eq!(changed["body"]["revision"], 4);
        assert_eq!(read(&*fixture.domain, &path)["body"]["schedule"]["title"], "Updated review");
        let deleted = encrypted_mutation(&*fixture.domain, &fixture.home, "phone", "DELETE",
            &path, None, ("phone", "delete", &[10u8;32]), || Ok(()));
        assert_eq!(deleted["body"]["ok"], true);
        assert_eq!(read(&*fixture.domain, "/schedules")["body"]["schedules"].as_array().unwrap().len(), 0);
        assert_eq!(read(&*fixture.domain, &path)["status"], 404);
    }

    #[tokio::test]
    async fn disabled_manual_claim_replays_same_run_after_interrupted_restart() {
        let fixture = Fixture::new();
        let mut draft = Fixture::draft();
        draft["enabled"] = json!(false);
        let created = encrypted_mutation(&*fixture.domain, &fixture.home, "phone",
            "POST", "/schedules", Some(&draft),
            ("phone", "create-disabled", &[11u8; 32]), || Ok(()));
        let path = format!("/schedules/{}/runs", created["body"]["id"].as_str().unwrap());
        let run = encrypted_mutation(&*fixture.domain, &fixture.home, "phone",
            "POST", &path, None, ("phone", "manual-disabled", &[12u8; 32]), || Ok(()));
        assert_eq!(run["status"], 202);
        let run_id = d::ScheduleRunId(run["body"]["run_id"].as_str().unwrap().into());
        let before = fixture.domain.state().unwrap();
        assert_eq!(before.schedule.runs[&run_id].origin, d::ScheduleRunOrigin::Manual);
        assert_eq!(before.schedule.schedules.values().next().unwrap().next_run, None);
        let restarted = crate::model_fixture::open(&fixture.home).unwrap();
        assert_eq!(restarted.state().unwrap().schedule.runs[&run_id].state,
            d::ScheduleRunState::Interrupted);
        assert_eq!(encrypted_mutation(&restarted, &fixture.home, "phone",
            "POST", &path, None, ("phone", "manual-disabled", &[12u8; 32]), || Ok(())), run);
        assert_eq!(restarted.state().unwrap().schedule.runs.len(), 1);
        crate::domain_schedule_runner::run_cycle(&restarted, &fixture.home, false).await.unwrap();
        assert!(restarted.state().unwrap().requests.is_empty());
    }

    #[test]
    fn route_and_draft_boundaries_do_not_accept_client_due_times() {
        assert!(approved_read_path("/schedules"));
        assert!(approved_read_path("/schedules/s_1"));
        assert!(!approved_read_path("/schedules/s_1/runs"));
        assert!(!approved_read_path("/schedules/%2e%2e"));
        assert!(approved_mutation_path("POST", "/schedules/s_1/runs", false));
        assert!(!approved_mutation_path("POST", "/schedules/s_1/runs", true));
        assert!(!approved_mutation_path("DELETE", "/schedules/s_1?x=1", false));
        let fixture = Fixture::new();
        let mut draft = Fixture::draft();
        draft["next_run"] = json!(1);
        let rejected = encrypted_mutation(&*fixture.domain, &fixture.home, "phone", "POST",
            "/schedules", Some(&draft), ("phone", "bad", &[1u8;32]), || Ok(()));
        assert_eq!(rejected["status"], 422);
        assert!(fixture.domain.state().unwrap().schedule.schedules.is_empty());
        let mut bad_interval = Fixture::draft();
        bad_interval["frequency"] = json!("every_days");
        bad_interval["interval"] = json!(0);
        bad_interval["start_at"] = json!(1000);
        let rejected = encrypted_mutation(&*fixture.domain, &fixture.home, "phone", "POST",
            "/schedules", Some(&bad_interval), ("phone", "bad-interval", &[2u8;32]), || Ok(()));
        assert_eq!(rejected["status"], 422);
    }
}
