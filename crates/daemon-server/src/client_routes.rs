// implements: github-reads
//! The routes the TUI and the CLI call on a domain daemon beyond the domain itself: the
//! live runtime of the Mac and its sessions, and what a session is doing. The domain stays
//! the only authority; nothing here decides an action.
#[cfg(test)]
use alondra_daemon_engine::live::LiveOf as _;
use crate::locks::Poisonable as _;
mod close;
mod mcp;
mod new_work;
mod pr_details;
mod reports;
mod tasks;

use crate::auth::Signed;
use alondra_engine_ports::Runtime;
use alondra_domain_model::{
    AgentId, DomainError, DomainState, InteractionPayload, Recipient, Scope, TaskId,
};
use axum::extract::rejection::JsonRejection;
use axum::extract::State;
use axum::http::{StatusCode, Uri};
use axum::response::{IntoResponse, Response};
use axum::routing::{post, put};
use axum::{Extension, Json, Router};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::sync::Arc;

pub(crate) use alondra_engine_ports::node_close::Sessions;
pub(crate) use new_work::Github;
pub(crate) use alondra_engine_ports::sdk::Relaunch;
#[cfg(test)]
pub(crate) use alondra_daemon_engine::live::Live;
pub(crate) use crate::reply::Reply;
pub use pr_details::PrView;
pub use pr_details::ViaGh;
pub(crate) use pr_details::Merge;
#[cfg(test)]
pub(crate) use pr_details::Viewed;
#[cfg(test)]
pub(crate) use pr_details::FakePrView;

pub struct Client {
    shared: std::sync::Weak<Self>,
    pub(crate) read_work: crate::blocking_work::BlockingWork,
    pub(crate) domain: Arc<dyn Runtime>,
    pub(crate) api: alondra_engine_ports::domain_api::DomainApi,
    home: PathBuf,
    pub(crate) gauges: alondra_engine_ports::machine::Gauges,
    /// A holder that panics leaves it whole, so it is recovered: `views::live` empties it instead.
    pub(crate) views_gauges: std::sync::Mutex<Option<(alondra_core::clock::Instant, Vec<alondra_view_model::Gauge>, Vec<alondra_view_model::Gauge>)>>,
    pub(crate) details: pr_details::PrDetails,
    /// The parts of GitHub given in place of the registered one, each `None` until given. A
    /// holder that panics leaves it whole, so it is recovered: one `Arc` swapped or cloned.
    pr_view: std::sync::Mutex<Option<Arc<dyn PrView>>>,
    pr_images: std::sync::Mutex<Option<Arc<dyn alondra_engine_ports::github::GitHubImages>>>,
    pr_merger: std::sync::Mutex<Option<Arc<dyn alondra_engine_ports::github::PrMerger>>>,
    pub(crate) views: crate::views::cache::Cache,
    pub(crate) feeds: crate::views::feed::Feeds,
    /// A holder that panics leaves it whole, so it is recovered: one `Arc` swapped or cloned.
    sessions: std::sync::Mutex<Arc<dyn Sessions>>,
    /// A holder that panics leaves it whole, so it is recovered: one `Arc` swapped or cloned.
    github: std::sync::Mutex<Option<Arc<dyn Github>>>,
    /// A holder that panics leaves it whole, so it is recovered: one assignment of a file already
    /// parsed.
    options: std::sync::Mutex<Option<alondra_core::options::OptionsFile>>,
    issue_cache: tokio::sync::Mutex<Option<alondra_engine_ports::issues::IssueList>>,
    pub(crate) live_reads: crate::views::live::LiveReadCache,
    pub(crate) live_snapshots: crate::views::live::LiveSnapshots,
    pub(crate) view_observation: crate::views::observation::Observation,
    pub(crate) mcp_probes: Arc<alondra_engine_ports::mcp::McpProbes>,
    pub(crate) models: Arc<crate::model_data::ModelData>,
    /// Set once by the root, which gives it what the engine knows.
    programs: std::sync::OnceLock<Arc<crate::program_updates::Programs>>,
    /// A holder that panics leaves it whole, so it is recovered: assigned only after the file is
    /// saved.
    device_languages: std::sync::Mutex<std::collections::HashMap<String, alondra_view_model::Lang>>,
    device_languages_path: PathBuf,
    /// A holder that panics leaves it whole, so it is recovered: one assignment or clone.
    report_cli: std::sync::Mutex<Option<PathBuf>>,
}

#[derive(Debug, PartialEq)]
pub(crate) enum Write {
    Close(String),
    NewRequest,
    OrchestratorMessage,
    Presence,
    CancelReason(String),
    ResolveConflicts(String),
    McpSignIn { card: String, step: mcp::Step },
    NewReport,
    SendReport(String),
    Programs,
}

/// The writes of this module by path, the way both the local listener and the relay name them.
pub(crate) fn parse_write(path: &str) -> Option<Write> {
    match path {
        "/requests" => return Some(Write::NewRequest),
        "/activity" => return Some(Write::Presence),
        "/reports" => return Some(Write::NewReport),
        "/programs" => return Some(Write::Programs),
        _ => {}
    }
    if path == "/orchestrator/messages" {
        return Some(Write::OrchestratorMessage);
    }
    if let Some((card, step)) = path.strip_prefix("/mcp-sign-ins/").and_then(|rest| rest.split_once('/')) {
        let step = mcp::Step::of(step)?;
        let target = alondra_engine_ports::mcp::Target::of(card).filter(|_| plain_id(card))?;
        if matches!(target, alondra_engine_ports::mcp::Target::Server(_)) && step == mcp::Step::Without {
            return None;
        }
        return Some(Write::McpSignIn { card: card.to_owned(), step });
    }
    if let Some(id) = path.strip_prefix("/pull-requests/").and_then(|rest| rest.strip_suffix("/resolve-conflicts")) {
        return crate::domain_api::decoded_pull_request_id(id).map(Write::ResolveConflicts);
    }
    if let Some(id) = path.strip_prefix("/reports/").and_then(|rest| rest.strip_suffix("/send")) {
        return crate::reports::is_report_id(id).then(|| Write::SendReport(id.to_owned()));
    }
    path.strip_prefix("/agents/")?.strip_suffix("/close")
        .filter(|id| plain_id(id)).map(|id| Write::Close(id.to_owned()))
}

pub(crate) fn approved_write_path(path: &str) -> bool {
    parse_write(path).is_some()
}

/// The writes that replace something in place, by path.
pub(crate) fn parse_put(path: &str) -> Option<Write> {
    path.strip_prefix("/tasks/")?.strip_suffix("/cancel-reason")
        .filter(|id| plain_id(id)).map(|id| Write::CancelReason(id.to_owned()))
}

/// The writes that are one domain command, which the relay journals atomically with it.
pub(crate) fn atomic_write_path(path: &str) -> bool {
    matches!(parse_write(path), Some(Write::NewRequest | Write::OrchestratorMessage))
}

#[derive(Debug, PartialEq)]
pub(crate) enum Route {
    Runtime,
    Activity(String),
    Search(String),
    FileChunk { reference: String, offset: u64, version: Option<String> },
    Options(Option<String>),
    Projects,
    Issues { refresh: bool },
    TaskHistory(String),
    /// A file of a crash report, whole, or from `offset` one page at a time.
    ReportFile { id: String, name: String, offset: Option<usize> },
}

fn plain_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 256 && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// Exactly one named parameter with a value.
fn single_query(query: &str, name: &str) -> Option<String> {
    let mut pairs = url::form_urlencoded::parse(query.as_bytes());
    let (key, value) = pairs.next()?;
    (key == name && !value.is_empty() && value.len() <= 2048 && pairs.next().is_none()).then(|| value.into_owned())
}

fn search_query(query: &str) -> Option<String> {
    single_query(query, "q")
}

fn file_chunk_query(query: &str) -> Option<Route> {
    let (mut reference, mut offset, mut version) = (None, None, None);
    for (key, value) in url::form_urlencoded::parse(query.as_bytes()) {
        match key.as_ref() {
            "path" if reference.is_none() && !value.is_empty() && value.len() <= 2048 && !value.contains('\0') => {
                reference = Some(value.into_owned());
            }
            "offset" if offset.is_none() && !value.is_empty() && value.bytes().all(|b| b.is_ascii_digit()) => {
                offset = value.parse::<u64>().ok();
            }
            "version" if version.is_none() && !value.is_empty() && value.len() <= 256
                && value.bytes().all(|b| b.is_ascii_digit() || b == b'-') => {
                version = Some(value.into_owned());
            }
            _ => return None,
        }
    }
    let offset = offset?;
    (offset == 0 || version.is_some()).then_some(Route::FileChunk { reference: reference?, offset, version })
}

/// The reads of this module by path and query, the way both the local listener and the
/// relay name them.
pub(crate) fn parse_read(path_and_query: &str) -> Option<Route> {
    let (path, query) = path_and_query.split_once('?').map_or((path_and_query, None), |(p, q)| (p, Some(q)));
    match (path, query) {
        ("/runtime", None) => Some(Route::Runtime),
        ("/agents/search", Some(query)) => search_query(query).map(Route::Search),
        ("/files/chunk", Some(query)) => file_chunk_query(query),
        ("/options", None) => Some(Route::Options(None)),
        ("/options", Some(query)) => single_query(query, "project").map(|project| Route::Options(Some(project))),
        ("/projects", None) => Some(Route::Projects),
        ("/issues", None) => Some(Route::Issues { refresh: false }),
        ("/issues", Some(query)) => single_query(query, "refresh").filter(|value| value == "1").map(|_| Route::Issues { refresh: true }),
        (path, None) if path.starts_with("/reports/") => report_file_route(path, None),
        (path, Some(query)) if path.starts_with("/reports/") => single_query(query, "offset")
            .filter(|offset| offset.len() <= 12 && offset.bytes().all(|b| b.is_ascii_digit()))
            .and_then(|offset| report_file_route(path, offset.parse().ok())),
        (path, None) if path.starts_with("/tasks/") => path.strip_prefix("/tasks/")?.strip_suffix("/history")
            .filter(|id| plain_id(id)).map(|id| Route::TaskHistory(id.to_owned())),
        (path, None) => path.strip_prefix("/agents/")?.strip_suffix("/activity")
            .filter(|id| plain_id(id)).map(|id| Route::Activity(id.to_owned())),
        _ => None,
    }
}

fn report_file_route(path: &str, offset: Option<usize>) -> Option<Route> {
    let (id, name) = path.strip_prefix("/reports/")?.split_once("/files/")?;
    let file_name = !name.is_empty() && name.len() <= 64 && !name.starts_with('.')
        && name.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_'));
    (crate::reports::is_report_id(id) && file_name).then(|| Route::ReportFile { id: id.to_owned(), name: name.to_owned(), offset })
}

pub(crate) fn approved_read_path(path_and_query: &str) -> bool {
    parse_read(path_and_query).is_some_and(|route| !matches!(route, Route::Runtime))
}

/// The steps of a chunked upload, which only the encrypted relay carries: on this Mac a
/// file is uploaded in one request.
pub(crate) fn upload_step(path: &str) -> Option<&str> {
    path.strip_prefix("/uploads/").filter(|step| matches!(*step, "start" | "chunk" | "finish" | "cancel"))
}

/// The catalog and prices of this daemon, listing what its accounts offer and its tasks used.
fn model_data(home: &Path, shared: std::sync::Weak<Client>) -> Arc<crate::model_data::ModelData> {
    let (catalog_url, prices_url) = crate::model_data::ModelData::urls(|name| std::env::var(name).ok());
    let listed = shared.clone();
    let relevant: crate::model_data::Relevant = Box::new(move || {
        let Some(client) = listed.upgrade() else { return Default::default() };
        let used = client.domain.live_read().used_models().unwrap_or_else(|error| {
            log!("cannot read the models the tasks used: {error:#}");
            Default::default()
        });
        crate::model_data::relevant_models(used, client.domain.read().state().model_catalogs.iter())
    });
    let changed: crate::model_data::Changed = Box::new(move || {
        let Some(client) = shared.upgrade() else { return };
        if let Err(error) = client.domain.fix_estimates() {
            log!("cannot estimate the cost of ended tasks: {error:#}");
        }
        client.feeds.wake();
    });
    let data = crate::model_data::ModelData::open(home.to_owned(), catalog_url, prices_url, relevant, changed);
    data.publish();
    data
}

impl Client {
    pub fn use_programs(&self, programs: Arc<crate::program_updates::Programs>) {
        let _ = self.programs.set(programs);
    }

    /// The screens are drawn again with what is known of the programs now.
    pub fn programs_changed(&self) {
        self.feeds.shared_changed();
    }

    /// Changes each time every open screen is told to read again.
    pub fn screen_changes(&self) -> tokio::sync::watch::Receiver<u64> {
        self.feeds.subscribe_shared()
    }

    pub fn programs(&self) -> Option<Arc<crate::program_updates::Programs>> {
        self.programs.get().cloned()
    }

    pub fn models(&self) -> Arc<crate::model_data::ModelData> {
        self.models.clone()
    }

    pub fn clear_scenario_gauges(&self) {
        *self.views_gauges.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = None;
    }
    pub async fn shared_tui_feed_work_for_test(
        &self, auth: &crate::auth::Auth, secret: &[u8; 32], device: &str, first_timestamp: i64,
    ) -> Result<(u64, usize), String> {
        let key = p256::ecdsa::SigningKey::from_slice(secret).map_err(|error| error.to_string())?;
        crate::views::feed_probe::shared_tui_feed_work(self, auth, &key, device, first_timestamp).await
    }

    pub(crate) fn shared(&self) -> Arc<Self> {
        self.shared.upgrade().expect("client still owned")
    }

    pub(crate) fn remember_language(&self, device: &str, lang: alondra_view_model::Lang) {
        let mut languages = self.device_languages.lock_or_recover("the device languages");
        if languages.get(device) == Some(&lang) {
            return;
        }
        let mut updated = languages.clone();
        updated.insert(device.to_owned(), lang);
        let next = self.device_languages_path.with_extension("json.next");
        let saved = serde_json::to_vec(&updated).map_err(anyhow::Error::from)
            .and_then(|bytes| std::fs::write(&next, bytes).map_err(anyhow::Error::from))
            .and_then(|()| std::fs::rename(&next, &self.device_languages_path).map_err(anyhow::Error::from));
        match saved {
            Ok(()) => *languages = updated,
            Err(error) => log!("could not save device language: {error:#}"),
        }
    }

    pub(crate) fn language_for_device(&self, device: &str) -> alondra_view_model::Lang {
        self.device_languages.lock_or_recover("the device languages").get(device).copied()
            .unwrap_or(alondra_view_model::Lang::En)
    }

    pub(crate) async fn cached_issues(&self) -> Option<alondra_engine_ports::issues::IssueList> {
        self.issue_cache.lock().await.clone()
    }

    pub(crate) fn open(domain: Arc<dyn Runtime>, home: &Path, gauges: alondra_engine_ports::machine::Gauges) -> Arc<Self> {
        let seconds = std::env::var("ALONDRA_VIEW_OBSERVE_SECONDS").ok();
        let delay = std::env::var("ALONDRA_VIEW_OBSERVE_DELAY_SECONDS").ok();
        let window = crate::views::observation::window(seconds.as_deref(), delay.as_deref());
        let client = Self::open_observed(domain, home, gauges, Default::default());
        if let Some(window) = window { let _ = client.start_view_observation(window.seconds, window.delay_seconds); }
        client
    }

    pub(crate) fn view_observation_is_running(&self) -> bool {
        self.view_observation.is_running()
    }

    pub(crate) fn start_view_observation(&self, seconds: u64, delay_seconds: u64) -> Result<(), crate::views::observation::StartError> {
        self.view_observation.start_window(seconds, delay_seconds)
    }

    pub(crate) fn open_observed(domain: Arc<dyn Runtime>, home: &Path, gauges: alondra_engine_ports::machine::Gauges,
        view_observation: crate::views::observation::Observation) -> Arc<Self> {
        let device_languages_path = home.join("device-languages.json");
        let device_languages = match std::fs::read(&device_languages_path) {
            Ok(bytes) => match serde_json::from_slice(&bytes) {
                Ok(languages) => languages,
                Err(error) => {
                    log!("could not read device languages: {error:#}");
                    Default::default()
                }
            },
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Default::default(),
            Err(error) => {
                log!("could not read device languages: {error:#}");
                Default::default()
            }
        };
        let api = alondra_engine_ports::domain_api::DomainApi::of(domain.ports());
        let read_work = api.runtime.work(&*domain, alondra_engine_ports::domain_api::Lane::Screen).clone();
        let machine = api.runtime.sessions(&*domain);
        let client = Arc::new_cyclic(|shared| Self {
            shared: shared.clone(),
            read_work,
            domain,
            api,
            home: home.to_owned(),
            gauges,
            views_gauges: Default::default(),
            details: pr_details::PrDetails::observed(view_observation.clone()),
            pr_view: Default::default(),
            pr_images: Default::default(),
            pr_merger: Default::default(),
            views: Default::default(),
            feeds: crate::views::feed::Feeds::observed(view_observation.clone()),
            sessions: std::sync::Mutex::new(machine),
            github: Default::default(),
            options: Default::default(),
            issue_cache: Default::default(),
            live_reads: Default::default(),
            live_snapshots: Default::default(),
            view_observation,
            mcp_probes: Default::default(),
            models: model_data(home, shared.clone()),
            programs: Default::default(),
            device_languages: std::sync::Mutex::new(device_languages),
            device_languages_path,
            report_cli: std::sync::Mutex::new(alondra_host::brew::own_cli()),
        });
        crate::views::feed::start_clock(&client);
        client
    }

    #[cfg(test)]
    pub(crate) fn use_sessions(&self, sessions: Arc<dyn Sessions>) {
        *self.sessions.lock_or_recover("the session control") = sessions;
    }

    pub(crate) async fn write(
        &self,
        user_id: &str,
        route: Write,
        body: &Value,
        transport: Option<alondra_engine_ports::journal::TransportIdentity<'_>>,
        authorize: &(dyn Fn() -> anyhow::Result<()> + Sync),
    ) -> anyhow::Result<Reply> {
        match route {
            Write::Close(id) => {
                authorize()?;
                self.close_session(&id, body).await
            }
            Write::ResolveConflicts(pr) => {
                authorize()?;
                Ok(self.resolve_conflicts(user_id, &pr, body).await)
            }
            Write::NewRequest => self.new_request(user_id, body, transport, authorize).await,
            Write::OrchestratorMessage => self.orchestrator_message(user_id, body, transport, authorize).await,
            Write::Presence => {
                authorize()?;
                Ok(self.presence(body))
            }
            Write::CancelReason(id) => {
                authorize()?;
                self.cancel_reason(&id, body)
            }
            Write::McpSignIn { card, step } => self.mcp_sign_in(user_id, &card, step, body, authorize).await,
            Write::NewReport => {
                authorize()?;
                Ok(self.new_report(body).await)
            }
            Write::SendReport(id) => {
                authorize()?;
                Ok(self.send_report(&id, body).await)
            }
            Write::Programs => {
                authorize()?;
                Ok(self.program_action(body).await)
            }
        }
    }

    /// `update` or `cancel` one program, `set_automatic`, `check_now` or `status`; it names a program and
    /// nothing else of what runs. Answers with how the programs stand afterwards.
    async fn program_action(&self, body: &Value) -> Reply {
        use crate::program_updates::Action;
        let Some(programs) = self.programs() else {
            return Reply::error(DomainError::new("unavailable", "this daemon does not update programs"));
        };
        let Ok(action) = serde_json::from_value::<Action>(body.clone()) else {
            return Reply::error(DomainError::new("invalid_input", "invalid request"));
        };
        let now = alondra_core::now_millis();
        let pressed = match action {
            Action::Update { program } => Some(programs.press(program, now)),
            Action::Cancel { program } => {
                programs.cancel(program);
                None
            }
            Action::SetAutomatic { on } => {
                programs.set_automatic(on);
                None
            }
            Action::CheckNow => {
                programs.check(now).await;
                None
            }
            Action::Status => None,
        };
        programs.advance(now).await;
        let mut answer = serde_json::json!({"programs": programs.status(alondra_view_model::Lang::En, now)});
        if let Some(pressed) = pressed {
            answer["pressed"] = serde_json::json!(pressed);
        }
        Reply::ok(answer)
    }

    async fn resolve_conflicts(&self, user_id: &str, pr: &str, body: &Value) -> Reply {
        if !body.as_object().is_some_and(|fields| fields.is_empty()) {
            return Reply::error(DomainError::new("invalid_input", "invalid request"));
        }
        let user = alondra_domain_model::Actor::User { user_id: user_id.to_owned() };
        let (name, pr) = (alondra_core::config::user_name(), pr.into());
        match self.api.messages.resolve_conflicts(&*self.domain, &self.home, &user, &name, &pr).await {
            Ok(answer) => Reply::ok(answer),
            Err(error) => Reply::error(error),
        }
    }

    pub(crate) fn home(&self) -> &Path {
        &self.home
    }

    /// Keeps the GitHub details of open pull requests current until the daemon stops.
    /// Keeps the details the apps show up to date, its calls to GitHub counted as the details'.
    pub async fn run(self: Arc<Self>, source: Arc<dyn PrView>) {
        alondra_engine_ports::github_limit::counted_as(alondra_engine_ports::github_limit::Origin::Details, self.keep_details(source)).await
    }

    async fn keep_details(self: Arc<Self>, source: Arc<dyn PrView>) {
        self.use_pr_view(source.clone());
        loop {
            let state = self.domain.state();
            self.details.refresh(&state, &*source).await;
            self.bring_pr_images(&state).await;
            self.hand_back_what_merging_leaves().await;
            alondra_core::clock::sleep(alondra_engine_ports::github::DETAILS_INTERVAL).await;
        }
    }

    pub(crate) async fn read(&self, path_and_query: &str) -> Option<Response> {
        match parse_read(path_and_query)? {
            Route::Issues { .. } | Route::FileChunk { .. } => return self.read_inner(path_and_query).await,
            _ => {}
        }
        let client = self.shared();
        let path = path_and_query.to_owned();
        let runtime = tokio::runtime::Handle::current();
        match crate::views::screen_times::in_turn(&self.read_work, crate::views::screen_times::Work::Read, move || runtime.block_on(client.read_inner(&path))).await {
            Ok(response) => response,
            Err(error) => {
                log!("client read worker failed: {error}");
                Some(storage())
            }
        }
    }

    /// Live gathering already owns the read lane; reacquiring it here would deadlock the lane.
    pub(crate) async fn read_inner(&self, path_and_query: &str) -> Option<Response> {
        Some(match parse_read(path_and_query)? {
            Route::Runtime => self.runtime(),
            Route::Activity(id) => self.activity(&id),
            Route::Search(query) => self.search(&query),
            Route::FileChunk { reference, offset, version } => self.file_chunk(reference, offset, version).await,
            Route::Options(project) => self.options_answer(project),
            Route::Projects => self.projects_answer(),
            Route::Issues { refresh } => self.issues_answer(refresh).await,
            Route::TaskHistory(id) => self.task_history(&id),
            Route::ReportFile { id, name, offset } => self.report_file(&id, &name, offset),
        })
    }

    /// A stored copy in verified chunks, for the relay.
    async fn file_chunk(&self, reference: String, offset: u64, version: Option<String>) -> Response {
        let home = self.home.clone();
        let reads = self.api.runtime.stored_reads(&*self.domain);
        let chunk = alondra_core::clock::spawn_blocking(move || reads.stored(&home, &reference, offset, version)).await;
        match chunk {
            Ok(Ok(chunk)) => Json(chunk).into_response(),
            _ => crate::domain_api::domain_error(DomainError::new("content_unavailable", "stored file content is unavailable")),
        }
    }

    fn runtime(&self) -> Response {
        let read = self.domain.read();
        let state = read.state();
        let orders: Vec<(String, alondra_domain_model::Revision)> = read.index().queue().iter()
            .filter_map(|id| state.interactions.get(id).map(|card| (format!("interaction:{}", id.0), card.order)))
            .collect();
        let revisions: Vec<_> = orders.iter().map(|(_, order)| *order).collect();
        let (state_times, request_times, revision_times, launches, cancel_reasons) = {
            let store = crate::views::screen_times::read(&*self.domain);
            match (store.task_state_times(), store.request_times(), store.revision_times(&revisions),
                store.request_launch_summaries(), store.cancel_reasons()) {
                (Ok(tasks), Ok(requests), Ok(revisions), Ok(launches), Ok(reasons)) => (tasks, requests, revisions, launches, reasons),
                _ => return storage(),
            }
        };
        let (machine, usage) = match &*self.gauges.lock_or_recover("the machine gauges") {
            Some((machine, usage, _)) => (json!(machine), json!(usage)),
            None => (Value::Null, Value::Null),
        };
        let nodes = alondra_engine_ports::live_view::runtime_nodes(self.api.live.nodes(&*self.domain), &state, |task| state_times.get(task).copied());
        let tasks: serde_json::Map<String, Value> = state.tasks.iter().map(|(id, task)| {
            let (_, effort) = launches.get(&task.request_id).cloned().unwrap_or_default();
            (id.0.clone(), json!({"project": task.project, "state_since": state_times.get(id),
                "effort": effort, "cancel_reason": cancel_reasons.get(id)}))
        }).collect();
        let requests: serde_json::Map<String, Value> = state.requests.iter().map(|(id, request)| {
            let answer = request.answer.clone().or_else(|| request_answer(&state, &id.0));
            (id.0.clone(), json!({"created_at": request_times.get(id),
                "withdrawn": request.withdrawn, "answer": answer, "title": request.title}))
        }).collect();
        let pull_requests: serde_json::Map<String, Value> = state.pull_requests.keys().map(|id| {
            (id.0.clone(), self.details.get(&id.0).map_or_else(|| json!({}), |details| json!(details)))
        }).collect();
        let inbox_times: serde_json::Map<String, Value> = orders.iter()
            .filter_map(|(id, order)| revision_times.get(order).map(|at| (id.clone(), json!(at)))).collect();
        Json(json!({
            "machine": machine, "usage": usage, "update": crate::updates::status(&self.home),
            "nodes": nodes, "tasks": tasks, "requests": requests,
            "pull_requests": pull_requests, "inbox_times": inbox_times,
            "orchestrator": self.api.orchestrator.status(self.domain.clone(), &self.home).ok(),
        })).into_response()
    }

    fn activity(&self, id: &str) -> Response {
        let state = self.domain.state();
        let agent = AgentId(id.to_owned());
        if !state.agents.contains_key(&agent) {
            return crate::domain_api::domain_error(DomainError::new("not_found", "agent does not exist"));
        }
        let mut threads = self.api.live.threads(&*self.domain, id).unwrap_or_default();
        let only_task = single_open_task(&state, &agent);
        for thread in &mut threads {
            let known = thread.task.as_ref().is_some_and(|task| state.tasks.contains_key(&TaskId(task.clone())));
            if !known {
                thread.task = only_task.clone();
            }
        }
        Json(json!({"activity": threads})).into_response()
    }

    fn search(&self, query: &str) -> Response {
        let state = self.domain.state();
        let nodes = self.api.live.nodes(&*self.domain);
        let candidates: Vec<(String, String)> = state.agents.values().map(|agent| {
            let node = nodes.iter().find(|node| node.session_id == agent.id.0);
            let tasks: Vec<&str> = state.tasks.values()
                .filter(|task| task.agent_id.as_ref() == Some(&agent.id)).map(|task| task.title.as_str()).collect();
            let text = format!("{} {} {} {} {}", agent.name, node.map_or(String::new(), |n| n.short_id.clone()),
                node.map_or(String::new(), |n| n.project()),
                node.and_then(|n| n.last_message.clone()).unwrap_or_default(), tasks.join(" "));
            (agent.id.0.clone(), text)
        }).collect();
        Json(json!({"via": "local", "sessions": crate::classify::search(query, candidates)})).into_response()
    }
}

/// The one task of the agent still open: a thread that names no task of the domain works on it.
fn single_open_task(state: &DomainState, agent: &AgentId) -> Option<String> {
    let mut open = state.tasks.values()
        .filter(|task| task.agent_id.as_ref() == Some(agent) && !task.state.terminal());
    let only = open.next()?;
    open.next().is_none().then(|| only.id.0.clone())
}

/// What the orchestrator told the user when it closed a request that needed no task.
fn request_answer(state: &DomainState, request: &str) -> Option<String> {
    state.interactions.values()
        .filter(|interaction| {
            matches!(&interaction.scope, Scope::Orchestrator { request_id: Some(id) } if id.0 == request)
                && interaction.recipient == Recipient::User
                && matches!(interaction.payload, InteractionPayload::Information { .. })
        })
        .max_by_key(|interaction| interaction.order)
        .map(|interaction| interaction.body.clone())
}

fn storage() -> Response {
    crate::domain_api::domain_error(DomainError::new("storage_unavailable", "daemon storage could not be read"))
}

fn forbidden() -> Response {
    crate::domain_api::domain_error(DomainError::new("forbidden", "signed user device required"))
}

async fn write(
    State(client): State<Arc<Client>>,
    signed: Option<Extension<Signed>>,
    uri: Uri,
    body: Result<Json<Value>, JsonRejection>,
) -> Response {
    let home = client.home().to_owned();
    let Some(device) = crate::domain_bootstrap::signed_device(&home, &signed) else {
        return forbidden();
    };
    let Some(route) = parse_write(uri.path()).or_else(|| parse_put(uri.path())) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let Ok(Json(body)) = body else {
        return Reply::error(DomainError::new("invalid_input", "invalid request body")).into_response();
    };
    if matches!(&route, Write::NewReport | Write::SendReport(_)) {
        let authorize = || -> anyhow::Result<()> { Ok(()) };
        return match client.write(&format!("device:{}", device.device_id), route, &body, None, &authorize).await {
            Ok(reply) => reply.into_response(),
            Err(_) => storage(),
        };
    }
    let lane = if matches!(&route, Write::Presence | Write::CancelReason(_)) {
        alondra_engine_ports::domain_api::Lane::Command
    } else { alondra_engine_ports::domain_api::Lane::External };
    let work = client.api.runtime.work(&*client.domain, lane).clone();
    let runtime = tokio::runtime::Handle::current();
    match work.run(move || runtime.block_on(alondra_foundation::runtime_mutex::user_first(async move {
        let authorize = || {
            crate::domain_bootstrap::signed_device(&home, &signed)
                .map(|_| ())
                .ok_or_else(|| anyhow::anyhow!("device approval was revoked"))
        };
        client.write(&format!("device:{}", device.device_id), route, &body, None, &authorize).await
    }))).await {
        Ok(Ok(reply)) => reply.into_response(),
        _ => storage(),
    }
}

/// A file of a crash report, for the preview of a screen on this Mac.
async fn report_file(
    State(client): State<Arc<Client>>,
    signed: Option<Extension<Signed>>,
    axum::extract::Path((id, name)): axum::extract::Path<(String, String)>,
    axum::extract::RawQuery(query): axum::extract::RawQuery,
) -> Response {
    if crate::domain_bootstrap::signed_device(client.home(), &signed).is_none() {
        return forbidden();
    }
    let query = query.map(|query| format!("?{query}")).unwrap_or_default();
    match client.read(&format!("/reports/{id}/files/{name}{query}")).await {
        Some(response) => response,
        None => StatusCode::NOT_FOUND.into_response(),
    }
}

/// A user resolves an uncertain delivery on this Mac the way a phone does through the relay.
async fn resolve_delivery(
    State(client): State<Arc<Client>>,
    signed: Option<Extension<Signed>>,
    axum::extract::Path(id): axum::extract::Path<String>,
    body: Result<Json<Value>, JsonRejection>,
) -> Response {
    let home = client.home().to_owned();
    let Some(device) = crate::domain_bootstrap::signed_device(&home, &signed) else {
        return forbidden();
    };
    let (Ok(Json(body)), Ok(attempt)) = (body, id.parse::<i64>()) else {
        return Reply::error(DomainError::new("invalid_input", "invalid delivery resolution")).into_response();
    };
    let digest: [u8; 32] = <sha2::Sha256 as sha2::Digest>::digest(body.to_string().as_bytes()).into();
    let request = format!("local-{}", crate::auth::random_hex(16));
    let domain = client.domain.clone();
    let resolved = alondra_core::clock::spawn_blocking(move || crate::domain_api::encrypted_resolve_delivery_runtime(
        &*domain, &home.clone(), &device.device_id, attempt, Some(&body), (&device.device_id, &request, &digest),
        || crate::domain_bootstrap::signed_device(&home, &signed).map(|_| ()).ok_or_else(|| anyhow::anyhow!("device approval was revoked")))).await;
    match resolved {
        Ok(Ok(result)) => {
            let status = StatusCode::from_u16(result["status"].as_u64().unwrap_or(500) as u16).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
            (status, Json(result["body"].clone())).into_response()
        }
        _ => storage(),
    }
}

pub(crate) fn router(client: Arc<Client>) -> Router {
    Router::new()
        .route("/orchestrator/messages", post(write))
        .route("/activity", post(write))
        .route("/programs", post(write))
        .route("/reports", post(write))
        .route("/reports/{id}/send", post(write))
        .route("/reports/{id}/files/{name}", axum::routing::get(report_file))
        .route("/mcp-sign-ins/{card}/{step}", post(write))
        .route("/tasks/{id}/cancel-reason", put(write))
        .route("/delivery-attempts/{id}/resolve", post(resolve_delivery))
        .with_state(client)
}

#[cfg(test)]
pub(crate) mod tests;
