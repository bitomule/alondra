// implements: daemon-memory
use alondra_core::accounts::Provider;
use alondra_domain_model::{DomainState, TaskId};
use anyhow::{Context, Result};
use rusqlite::{Connection, OptionalExtension, params};

use super::repository::exec;

pub(super) const SCHEMA: &str = "CREATE TABLE IF NOT EXISTS account_logins(singleton INTEGER PRIMARY KEY CHECK(singleton=1), logins TEXT NOT NULL CHECK(json_valid(logins)));\
CREATE TABLE IF NOT EXISTS task_providers(task_id TEXT PRIMARY KEY REFERENCES tasks(id), provider TEXT NOT NULL CHECK(provider IN('claude','codex','antigravity')));\
CREATE TABLE IF NOT EXISTS account_configuration(singleton INTEGER PRIMARY KEY CHECK(singleton=1), account_order TEXT NOT NULL CHECK(json_valid(account_order)), config_version TEXT NOT NULL);\
CREATE TABLE IF NOT EXISTS account_model_catalogs(provider TEXT NOT NULL, account TEXT NOT NULL, catalog TEXT NOT NULL CHECK(json_valid(catalog)), PRIMARY KEY(provider,account));\
CREATE TABLE IF NOT EXISTS task_selections(task_id TEXT PRIMARY KEY REFERENCES tasks(id), selection TEXT NOT NULL CHECK(json_valid(selection)), pending TEXT CHECK(pending IS NULL OR json_valid(pending)));\
CREATE TABLE IF NOT EXISTS task_move_refusals(task_id TEXT PRIMARY KEY REFERENCES tasks(id), refused TEXT NOT NULL CHECK(json_valid(refused)));\
CREATE TABLE IF NOT EXISTS task_fresh_sessions(task_id TEXT PRIMARY KEY REFERENCES tasks(id), cause TEXT NOT NULL CHECK(json_valid(cause)));\
CREATE TABLE IF NOT EXISTS task_action_runs(task_id TEXT PRIMARY KEY REFERENCES tasks(id), runs TEXT NOT NULL CHECK(json_valid(runs)));\
CREATE TABLE IF NOT EXISTS task_cancelled_new_sessions(task_id TEXT PRIMARY KEY REFERENCES tasks(id), cancelled TEXT NOT NULL CHECK(json_valid(cancelled)));\
CREATE TABLE IF NOT EXISTS task_native_retries(task_id TEXT PRIMARY KEY REFERENCES tasks(id), retries TEXT NOT NULL CHECK(json_valid(retries)));\
CREATE TABLE IF NOT EXISTS task_node_tools(task_id TEXT PRIMARY KEY REFERENCES tasks(id), tools TEXT NOT NULL CHECK(json_valid(tools)));\
CREATE TABLE IF NOT EXISTS model_profiles(singleton INTEGER PRIMARY KEY CHECK(singleton=1), profiles TEXT NOT NULL CHECK(json_valid(profiles)), config_version TEXT NOT NULL);\
CREATE TABLE IF NOT EXISTS schedule_paid_accounts(schedule_id TEXT PRIMARY KEY REFERENCES schedules(id), account TEXT NOT NULL CHECK(json_valid(account)));";

/// A database made before tasks ran on Antigravity keeps a provider check that refuses it: the table
/// is made again with the check of `SCHEMA`, its rows as they were.
pub(super) fn upgrade(c: &Connection) -> Result<()> {
    let table: String = c.query_row("SELECT sql FROM sqlite_schema WHERE type='table' AND name='task_providers'", [], |row| row.get(0))?;
    if !table.contains("'antigravity'") {
        c.execute_batch("ALTER TABLE task_providers RENAME TO task_providers_previous;")?;
        c.execute_batch(SCHEMA)?;
        c.execute_batch("INSERT INTO task_providers SELECT * FROM task_providers_previous; DROP TABLE task_providers_previous;")?;
    }
    Ok(())
}

pub(super) fn save(c: &Connection, before: &DomainState, after: &DomainState) -> Result<()> {
    // A task the command did not write holds what it held before, so only those it wrote are saved.
    let changed: Vec<&alondra_domain_model::Task> = after.tasks.changes_from(&before.tasks).changed.into_iter().map(|id| &after.tasks[id]).collect();
    if before.account_logins != after.account_logins {
        exec(c, "INSERT INTO account_logins(singleton,logins) VALUES(1,?1) ON CONFLICT(singleton) DO UPDATE SET logins=excluded.logins", [serde_json::to_string(&after.account_logins)?])?;
    }
    for schedule in after.schedule.schedules.values().filter(|schedule| before.schedule.schedules.get(&schedule.id).and_then(|prior| prior.paid_account_grant.as_ref()) != schedule.paid_account_grant.as_ref()) {
        match &schedule.paid_account_grant {
            Some(account) => { exec(c, "INSERT INTO schedule_paid_accounts(schedule_id,account) VALUES(?1,?2) ON CONFLICT(schedule_id) DO UPDATE SET account=excluded.account", params![schedule.id.0, serde_json::to_string(account)?])?; }
            None => { exec(c, "DELETE FROM schedule_paid_accounts WHERE schedule_id=?1", [&schedule.id.0])?; }
        }
    }
    for task in changed.iter().copied().filter(|task| before.tasks.get(&task.id).map_or(task.provider != Provider::Claude, |prior| prior.provider != task.provider)) {
        if task.provider != Provider::Claude {
            exec(c, "INSERT INTO task_providers(task_id,provider) VALUES(?1,?2) ON CONFLICT(task_id) DO UPDATE SET provider=excluded.provider", params![task.id.0, task.provider.as_str()])?;
        } else {
            exec(c, "DELETE FROM task_providers WHERE task_id=?1", params![task.id.0])?;
        }
    }
    for task in changed.iter().copied().filter(|task| before.tasks.get(&task.id).map_or(task.selection.is_some(), |prior| prior.selection != task.selection || prior.pending_selection != task.pending_selection)) {
        if let Some(selection) = &task.selection {
            exec(c, "INSERT INTO task_selections(task_id,selection,pending) VALUES(?1,?2,?3) ON CONFLICT(task_id) DO UPDATE SET selection=excluded.selection,pending=excluded.pending",
                params![task.id.0, serde_json::to_string(selection)?, task.pending_selection.as_ref().map(serde_json::to_string).transpose()?])?;
        } else {
            exec(c, "DELETE FROM task_selections WHERE task_id=?1", params![task.id.0])?;
        }
    }
    for task in changed.iter().copied().filter(|task| before.tasks.get(&task.id).map_or(task.move_refused.is_some(), |prior| prior.move_refused != task.move_refused)) {
        match &task.move_refused {
            Some(refused) => { exec(c, "INSERT INTO task_move_refusals(task_id,refused) VALUES(?1,?2) ON CONFLICT(task_id) DO UPDATE SET refused=excluded.refused", params![task.id.0, serde_json::to_string(refused)?])?; }
            None => { exec(c, "DELETE FROM task_move_refusals WHERE task_id=?1", [&task.id.0])?; }
        }
    }
    for task in changed.iter().copied().filter(|task| before.tasks.get(&task.id).map_or(task.fresh_session.is_some(), |prior| prior.fresh_session != task.fresh_session)) {
        match &task.fresh_session {
            Some(cause) => { exec(c, "INSERT INTO task_fresh_sessions(task_id,cause) VALUES(?1,?2) ON CONFLICT(task_id) DO UPDATE SET cause=excluded.cause", params![task.id.0, serde_json::to_string(cause)?])?; }
            None => { exec(c, "DELETE FROM task_fresh_sessions WHERE task_id=?1", [&task.id.0])?; }
        }
    }
    for task in changed.iter().copied().filter(|task| before.tasks.get(&task.id).map_or(!task.action_runs.is_empty(), |prior| prior.action_runs != task.action_runs)) {
        if task.action_runs.is_empty() {
            exec(c, "DELETE FROM task_action_runs WHERE task_id=?1", [&task.id.0])?;
        } else {
            exec(c, "INSERT INTO task_action_runs(task_id,runs) VALUES(?1,?2) ON CONFLICT(task_id) DO UPDATE SET runs=excluded.runs", params![task.id.0, serde_json::to_string(&task.action_runs)?])?;
        }
    }
    for task in changed.iter().copied().filter(|task| before.tasks.get(&task.id).map_or(task.cancelled_new_session.is_some(), |prior| prior.cancelled_new_session != task.cancelled_new_session)) {
        match &task.cancelled_new_session {
            Some(cancelled) => { exec(c, "INSERT INTO task_cancelled_new_sessions(task_id,cancelled) VALUES(?1,?2) ON CONFLICT(task_id) DO UPDATE SET cancelled=excluded.cancelled", params![task.id.0, serde_json::to_string(cancelled)?])?; }
            None => { exec(c, "DELETE FROM task_cancelled_new_sessions WHERE task_id=?1", [&task.id.0])?; }
        }
    }
    for task in changed.iter().copied().filter(|task| before.tasks.get(&task.id).map_or(task.native_retries.is_some(), |prior| prior.native_retries != task.native_retries)) {
        match &task.native_retries {
            Some(retries) => { exec(c, "INSERT INTO task_native_retries(task_id,retries) VALUES(?1,?2) ON CONFLICT(task_id) DO UPDATE SET retries=excluded.retries", params![task.id.0, serde_json::to_string(retries)?])?; }
            None => { exec(c, "DELETE FROM task_native_retries WHERE task_id=?1", [&task.id.0])?; }
        }
    }
    for task in changed.iter().copied().filter(|task| before.tasks.get(&task.id).map_or(task.node_tools.is_some(), |prior| prior.node_tools != task.node_tools)) {
        match &task.node_tools {
            Some(tools) => { exec(c, "INSERT INTO task_node_tools(task_id,tools) VALUES(?1,?2) ON CONFLICT(task_id) DO UPDATE SET tools=excluded.tools", params![task.id.0, serde_json::to_string(tools)?])?; }
            None => { exec(c, "DELETE FROM task_node_tools WHERE task_id=?1", [&task.id.0])?; }
        }
    }
    if before.account_order != after.account_order || before.account_config_version != after.account_config_version {
        exec(c, "INSERT INTO account_configuration(singleton,account_order,config_version) VALUES(1,?1,?2) ON CONFLICT(singleton) DO UPDATE SET account_order=excluded.account_order,config_version=excluded.config_version",
            params![serde_json::to_string(&after.account_order)?, after.account_config_version])?;
    }
    if before.model_profiles != after.model_profiles || before.model_profiles_version != after.model_profiles_version {
        exec(c, "INSERT INTO model_profiles(singleton,profiles,config_version) VALUES(1,?1,?2) ON CONFLICT(singleton) DO UPDATE SET profiles=excluded.profiles,config_version=excluded.config_version",
            params![serde_json::to_string(&after.model_profiles)?, after.model_profiles_version])?;
    }
    for gone in before.model_catalogs.iter().filter(|old| !after.model_catalogs.iter().any(|new| old.account == new.account)) {
        exec(c, "DELETE FROM account_model_catalogs WHERE provider=?1 AND account=?2", params![gone.account.provider.as_str(), gone.account.account.as_str()])?;
    }
    for catalog in after.model_catalogs.iter().filter(|new| !before.model_catalogs.contains(new)) {
        exec(c, "INSERT INTO account_model_catalogs(provider,account,catalog) VALUES(?1,?2,?3) ON CONFLICT(provider,account) DO UPDATE SET catalog=excluded.catalog",
            params![catalog.account.provider.as_str(), catalog.account.account.as_str(), serde_json::to_string(catalog)?])?;
    }
    Ok(())
}

pub(super) fn load(c: &Connection, state: &mut DomainState) -> Result<()> {
    let exists = |table: &str| c.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE type='table' AND name=?1)", [table], |row| row.get::<_, bool>(0));
    if exists("schedule_paid_accounts")? {
        let mut statement = c.prepare("SELECT schedule_id,account FROM schedule_paid_accounts")?;
        for row in statement.query_map([], |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)))? {
            let (id, account) = row?;
            state.schedule.schedules.get_mut(&alondra_domain_model::ScheduleId(id)).context("paid grant schedule missing")?.paid_account_grant = Some(serde_json::from_str(&account)?);
        }
    }
    if exists("account_logins")? && let Some(logins) = c.query_row("SELECT logins FROM account_logins WHERE singleton=1", [], |row| row.get::<_, String>(0)).optional()? {
        state.account_logins = serde_json::from_str(&logins)?;
    }
    if exists("task_providers")? {
        let mut statement = c.prepare("SELECT task_id,provider FROM task_providers")?;
        for row in statement.query_map([], |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)))? {
            let (id, provider) = row?;
            state.tasks.get_mut(&TaskId::from(id)).context("provider task missing")?.provider = Provider::parse(&provider).map_err(anyhow::Error::msg)?;
        }
    }
    if exists("account_configuration")?
        && let Some((order, version)) = c.query_row("SELECT account_order,config_version FROM account_configuration WHERE singleton=1", [], |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))).optional()?
    {
        state.account_order = serde_json::from_str(&order)?;
        state.account_config_version = version;
    }
    if exists("task_selections")? {
        let mut statement = c.prepare("SELECT task_id,selection,pending FROM task_selections")?;
        for row in statement.query_map([], |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?, row.get::<_, Option<String>>(2)?)))? {
            let (id, selection, pending) = row?;
            let task = state.tasks.get_mut(&TaskId::from(id)).context("selection task missing")?;
            task.selection = Some(serde_json::from_str(&selection)?);
            task.pending_selection = pending.as_deref().map(serde_json::from_str).transpose()?;
        }
    }
    if exists("task_move_refusals")? {
        let mut statement = c.prepare("SELECT task_id,refused FROM task_move_refusals")?;
        for row in statement.query_map([], |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)))? {
            let (id, refused) = row?;
            state.tasks.get_mut(&TaskId::from(id)).context("move refusal task missing")?.move_refused = Some(serde_json::from_str(&refused)?);
        }
    }
    if exists("task_fresh_sessions")? {
        let mut statement = c.prepare("SELECT task_id,cause FROM task_fresh_sessions")?;
        for row in statement.query_map([], |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)))? {
            let (id, cause) = row?;
            state.tasks.get_mut(&TaskId::from(id)).context("fresh session task missing")?.fresh_session = Some(serde_json::from_str(&cause)?);
        }
    }
    if exists("task_action_runs")? {
        let mut statement = c.prepare("SELECT task_id,runs FROM task_action_runs")?;
        for row in statement.query_map([], |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)))? {
            let (id, runs) = row?;
            state.tasks.get_mut(&TaskId::from(id)).context("action runs task missing")?.action_runs = serde_json::from_str(&runs)?;
        }
    }
    if exists("task_cancelled_new_sessions")? {
        let mut statement = c.prepare("SELECT task_id,cancelled FROM task_cancelled_new_sessions")?;
        for row in statement.query_map([], |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)))? {
            let (id, cancelled) = row?;
            state.tasks.get_mut(&TaskId::from(id)).context("cancelled new session task missing")?.cancelled_new_session = Some(serde_json::from_str(&cancelled)?);
        }
    }
    if exists("task_native_retries")? {
        let mut statement = c.prepare("SELECT task_id,retries FROM task_native_retries")?;
        for row in statement.query_map([], |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)))? {
            let (id, retries) = row?;
            state.tasks.get_mut(&TaskId::from(id)).context("native retries task missing")?.native_retries = Some(serde_json::from_str(&retries)?);
        }
    }
    if exists("task_node_tools")? {
        let mut statement = c.prepare("SELECT task_id,tools FROM task_node_tools")?;
        for row in statement.query_map([], |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)))? {
            let (id, tools) = row?;
            state.tasks.get_mut(&TaskId::from(id)).context("node tools task missing")?.node_tools = Some(serde_json::from_str(&tools)?);
        }
    }
    if exists("account_model_catalogs")? {
        let mut statement = c.prepare("SELECT catalog FROM account_model_catalogs ORDER BY provider,account")?;
        for row in statement.query_map([], |row| row.get::<_, String>(0))? {
            state.model_catalogs.push(serde_json::from_str(&row?)?);
        }
    }
    if exists("model_profiles")?
        && let Some((profiles, version)) = c.query_row("SELECT profiles,config_version FROM model_profiles WHERE singleton=1", [], |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))).optional()?
    {
        state.model_profiles = serde_json::from_str(&profiles)?;
        state.model_profiles_version = version;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use alondra_core::accounts::{AccountId, AccountKey};
    use alondra_core::model_selection::AccountModelCatalog;

    #[test]
    fn a_store_made_before_antigravity_nodes_keeps_its_tasks_and_takes_an_antigravity_one() {
        let c = Connection::open_in_memory().unwrap();
        c.execute_batch("CREATE TABLE tasks(id TEXT PRIMARY KEY); INSERT INTO tasks VALUES('t-codex'),('t-antigravity');\
            CREATE TABLE task_providers(task_id TEXT PRIMARY KEY REFERENCES tasks(id), provider TEXT NOT NULL CHECK(provider IN('claude','codex')));\
            INSERT INTO task_providers VALUES('t-codex','codex');").unwrap();
        assert!(c.execute("INSERT INTO task_providers VALUES('t-antigravity','antigravity')", []).is_err(), "the old check refuses Antigravity");
        c.execute_batch(SCHEMA).unwrap();
        upgrade(&c).unwrap();
        upgrade(&c).unwrap();
        c.execute("INSERT INTO task_providers VALUES('t-antigravity','antigravity')", []).unwrap();
        let rows: Vec<(String, String)> = c.prepare("SELECT task_id,provider FROM task_providers ORDER BY task_id").unwrap()
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?))).unwrap().map(Result::unwrap).collect();
        assert_eq!(rows, [("t-antigravity".to_owned(), "antigravity".to_owned()), ("t-codex".to_owned(), "codex".to_owned())]);
        c.execute("DELETE FROM task_providers WHERE task_id='t-antigravity'", []).unwrap();
        assert!(c.execute("INSERT INTO task_providers VALUES('t-antigravity','other')", []).is_err(), "only providers Alondra knows");
    }

    #[test]
    fn pre_provider_stores_have_no_phantom_accounts_or_catalogs() {
        let c = Connection::open_in_memory().unwrap();
        let mut state = DomainState::new("fixture");
        load(&c, &mut state).unwrap();
        assert!(state.accounts.is_empty());
        assert!(state.account_logins.is_empty());
        assert!(state.account_order.is_empty());
        assert!(state.model_catalogs.is_empty());
    }

    #[test]
    fn codex_login_presentation_survives_restart_without_persisting_credentials() {
        use alondra_domain_model::{AccountLogin, AccountLoginPhase};
        let c = Connection::open_in_memory().unwrap(); c.execute_batch(SCHEMA).unwrap();
        let before = DomainState::new("fixture"); let mut after = before.clone();
        after.account_logins.push(AccountLogin { account: AccountKey::native(Provider::Codex), attempt: "fixture".into(), started_at: 1,
            phase: AccountLoginPhase::Pending, challenge: Some(alondra_core::codex_login::Challenge { url: "https://auth.openai.com/codex/device".into(), code: "ABCD-1234".into() }), error: None });
        save(&c, &before, &after).unwrap();
        let mut loaded = before.clone(); load(&c, &mut loaded).unwrap();
        assert_eq!(loaded.account_logins, after.account_logins);
        let stored: String = c.query_row("SELECT logins FROM account_logins", [], |row| row.get(0)).unwrap();
        assert!(!stored.contains("token"));
    }

    #[test]
    fn global_order_and_colliding_catalog_slugs_survive_restarts_and_removal() {
        let c = Connection::open_in_memory().unwrap();
        c.execute_batch(SCHEMA).unwrap();
        let before = DomainState::new("fixture");
        let mut after = before.clone();
        let named = AccountId::parse("work").unwrap();
        let keys = [AccountKey::new(Provider::Codex, named.clone()), AccountKey::new(Provider::Claude, named)];
        after.account_order = keys.to_vec();
        after.account_config_version = "config-hash".into();
        after.model_catalogs = keys.iter().map(|key| AccountModelCatalog {
            account: key.clone(), revision: key.provider.as_str().into(), models: vec![], native_default: None, measured_at: 1,
        }).collect();
        save(&c, &before, &after).unwrap();
        let mut loaded = before.clone();
        load(&c, &mut loaded).unwrap();
        assert_eq!(loaded.account_order, keys);
        assert_eq!(loaded.account_config_version, "config-hash");
        assert_eq!(loaded.model_catalogs.len(), 2);
        after.model_catalogs.retain(|catalog| catalog.account.provider == Provider::Codex);
        save(&c, &loaded, &after).unwrap();
        loaded.model_catalogs.clear();
        load(&c, &mut loaded).unwrap();
        assert_eq!(loaded.model_catalogs[0].account, keys[0]);
        assert_eq!(loaded.model_catalogs.len(), 1);
    }
}
