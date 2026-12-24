// implements: session-recovery
//! What a launch checks before any host starts for a task that has a session. A host that
//! resumes a session whose work folder or transcript is gone ends before Claude says anything,
//! and trying it again fails the same way, so the launch reads two facts first: the task's folder
//! is on disk, and Claude Code's transcript of the session was written from that folder. A
//! missing folder is made again; either loss starts a new session that takes over from the task's
//! records, and no card reaches the user.
use super::*;
use super::session_refresh::{Conversation, session_of};
use alondra_domain_model::{FreshSessionCause, HostLostCause, LaunchDecision, LaunchFacts, NEW_SESSIONS_IN_A_ROW, NEW_SESSIONS_RAN_OUT, NextHost, RefusedLaunchCause};
use alondra_engine_ports::agent_host::LaunchRefusal;
use alondra_engine_ports::claude_history;
use alondra_engine_ports::worktrees::{LaunchError, Recreated};
use crate::provider_transition::{Anew, request_refresh};

/// What the launch does once the facts are read.
pub(super) enum Launch {
    /// The host resumes the session.
    Resumes,
    /// The host starts a session of its own, with the task's mission as its first input.
    StartsAnew,
}

/// Reads the facts for the host about to launch for `task`, in `conversation`'s folder, and acts on
/// them: makes the folder again, locks it, and either lets the session resume, starts the new
/// session on its own when there is nothing to hand over, or asks for the change of session that
/// carries the task's records over, in which case no host launches here (`Failed::stepped_aside`).
/// `resumable` says a host would resume a session; `host_state` is the folder of the host's state,
/// and `ended` hands over the claim on the ended host that holds it, which proves its end to the change.
pub(super) fn before_launch(domain: &Arc<dyn Runtime>, task: &TaskId, host_state: &std::path::Path, conversation: &Conversation, resumable: bool, scope: &AuthorityScope,
    ended: &mut dyn FnMut() -> Option<alondra_engine_ports::agent_host::EndedHost>) -> Result<Launch, Failed> {
    let lock = domain.sdk_owners().recovery_lock(task);
    let _one_at_a_time = lock.lock_or_recover("the recovery of a task's session");
    if crate::provider_transition::holds_execution(&**domain, task) {
        return Ok(Launch::Resumes);
    }
    let directory = std::path::Path::new(&conversation.directory);
    let folder = ensure_folder(domain, task, directory)?;
    let session = resumable.then(|| session_known(domain, task)).flatten();
    let provider = domain.read().state().tasks.get(task).map(|task| task.provider).unwrap_or_default();
    let missing = domain.read().state().tasks.get(task).and_then(|task| task.host_failures.missing.clone());
    let earlier = earlier_directories(&**domain, task, &conversation.directory)?;
    let facts = LaunchFacts {
        never_started: goes_anew(&domain.state(), task),
        has_session: session.is_some(),
        recreated: folder.recreated,
        cancelled: cancelled_in(domain, task),
        transcript_found: missing.is_none_or(|missing| session.as_ref() != Some(&missing)) && history_found(provider, &conversation.native_environment, session.as_deref(), directory, &earlier),
    };
    let decision = match facts.decision() {
        LaunchDecision::Resume if facts.has_session && model_replaced(domain, task, host_state) => LaunchDecision::Fresh(FreshSessionCause::ModelReplaced),
        decision => decision,
    };
    let LaunchDecision::Fresh(cause) = decision else { return Ok(Launch::Resumes) };
    if folder.moved_to.is_none() && !domain.state().ran_a_turn(task) {
        if kept_by_claude(&**domain, task, conversation)? {
            return Ok(Launch::Resumes);
        }
        let why = cause.key();
        record_cause(domain, scope, task, cause)?;
        log!("{task} starts a new session, {} in a row: {why}; the one before ran no turn", new_session_number(&**domain, task));
        return Ok(Launch::StartsAnew);
    }
    let requested = domain.own(scope.clone(), |owner| {
        let requested = request_refresh(owner, &**domain, task, host_state.to_path_buf(), Anew::Fresh { cause: cause.clone(), directory: folder.moved_to.clone() })?;
        if let Some(proof) = ended().filter(|proof| proof.state_dir() == host_state) {
            crate::provider_transition::keep_fence(&**domain, &requested, proof);
        }
        Ok(requested)
    });
    match requested {
        Ok((id, _)) => {
            log!("{task} starts a new session ({id}), {} in a row, with its records instead of resuming its session: {}", new_session_number(&**domain, task), cause.key());
            Err(Failed::stepped_aside(format!("its session cannot open ({}): a new one takes it over", cause.key())))
        }
        Err(error) => Err(unprepared("", &error)),
    }
}

/// Whether the hosts that resumed the session of `task` failed so often that a new one is due.
fn goes_anew(state: &DomainState, task: &TaskId) -> bool {
    state.next_host(task) == NextHost::StartsAnew || state.tries_again_anew(task)
}

/// Which of the new sessions in a row that `task` may have it has now: `1 of 2`.
pub(super) fn new_session_number(domain: &dyn Runtime, task: &TaskId) -> String {
    let count = domain.read().state().tasks.get(task).map_or(0, |task| task.host_failures.new_sessions);
    format!("{count} of {NEW_SESSIONS_IN_A_ROW}")
}

/// Whether the task's model is no longer the one its session ran: the orchestrator chose another
/// because the account stopped offering it, and a session goes on only with the model it ran, so
/// the task goes on in a new session of the model chosen.
fn model_replaced(domain: &Arc<dyn Runtime>, task: &TaskId, host_state: &std::path::Path) -> bool {
    use alondra_daemon_engine_model::LaunchOptionsFile as _;
    let ran = alondra_daemon_engine_model::LaunchOptions::load(host_state).ok()
        .and_then(|options| options.selection).and_then(|selection| selection.effective).map(|effective| effective.model);
    let chosen = domain.read().state().tasks.get(task).and_then(|task| task.selection.clone()).and_then(|selection| selection.effective).map(|effective| effective.model);
    matches!((ran, chosen), (Some(ran), Some(chosen)) if ran != chosen)
}

/// What a launch found of the task's folder once it is there.
#[derive(Default)]
struct Folder {
    /// What made it again, when it was gone.
    recreated: Option<FreshSessionCause>,
    /// Where it is now, when it could not come back where it was.
    moved_to: Option<String>,
}

/// Makes the folder of the task again when it is gone or is no longer a worktree, and locks it while the task is open: what
/// every launch needs, also one that carries the session on in another account. A folder that cannot come back where it was
/// is replaced by a new one, which only a new session can work in.
fn ensure_folder(domain: &Arc<dyn Runtime>, task: &TaskId, directory: &std::path::Path) -> Result<Folder, Failed> {
    let (runtime, id) = (Arc::clone(domain), task.clone());
    let restored = blocking(async move { runtime.engine().restore_idle_worktrees(&id).await });
    let there = stands(domain, directory);
    let from_base = match restored {
        Ok(base) => base,
        Err(error) if !there && matches!(error.downcast_ref::<LaunchError>(), Some(why @ LaunchError::Workspace(_)) if !why.ran_out_of_disk()) => None,
        Err(error) => return Err(not_restored(task, directory, error)),
    };
    if there {
        lock_folder(domain, task, directory);
        return Ok(Folder { recreated: from_base.map(|base| FreshSessionCause::WorktreeRecreatedFromBase { base }), moved_to: None });
    }
    match recreate(domain, task, directory) {
        Ok(recreated) => Ok(Folder { recreated, moved_to: None }),
        Err(why @ LaunchError::Workspace(_)) if !why.ran_out_of_disk() => {
            let (moved_to, cause) = replace(domain, task, directory).map_err(|error| {
                log!("{task} got no new work folder in place of {}: {error}", directory.display());
                not_made(task, directory, if matches!(error, LaunchError::Workspace(_)) { why } else { error })
            })?;
            Ok(Folder { recreated: Some(cause), moved_to: Some(moved_to) })
        }
        Err(error) => Err(not_made(task, directory, error)),
    }
}

/// Whether the task's folder is there to work in: it exists and is not a worktree that broke.
pub(super) fn stands(domain: &Arc<dyn Runtime>, directory: &std::path::Path) -> bool {
    directory.exists() && !domain.ports().worktrees().is_broken(directory)
}

/// Why the folder released while the task waited did not come back.
pub(super) fn not_restored(task: &TaskId, directory: &std::path::Path, error: anyhow::Error) -> Failed {
    match error.downcast::<LaunchError>() {
        Ok(why) => not_made(task, directory, why),
        Err(error) => Failed::new(format!("{error:#}")),
    }
}

/// The folder of a task whose session goes on as it is, in another account or model, made again
/// when it is gone: nothing else of the launch changes.
pub(super) fn keep_folder(domain: &Arc<dyn Runtime>, task: &TaskId, directory: &std::path::Path) -> Result<(), Failed> {
    let lock = domain.sdk_owners().recovery_lock(task);
    let _one_at_a_time = lock.lock_or_recover("the recovery of a task's session");
    match ensure_folder(domain, task, directory)?.moved_to {
        Some(folder) => Err(Failed::new(format!("its work folder could not be made again where it was: its next session works in {folder}"))),
        None => Ok(()),
    }
}

/// Why a new session was asked for in place of the session the task's execution would resume and
/// cancelled before any host started in it, while the task is still in that session.
fn cancelled_in(domain: &Arc<dyn Runtime>, task: &TaskId) -> Option<FreshSessionCause> {
    let read = domain.read();
    let state = read.state();
    let current = state.lifecycle_of(task).ok()?.execution()?.conversation().as_str().to_owned();
    state.tasks.get(task)?.cancelled_new_session.as_ref().filter(|cancelled| cancelled.conversation == current).map(|cancelled| cancelled.cause.clone())
}

/// Whether the history of `session` is there to resume, for a provider that keeps it where Alondra
/// can look.
pub(super) fn history_found(provider: alondra_core::accounts::Provider, environment: &BTreeMap<String, String>, session: Option<&str>, directory: &std::path::Path, earlier: &[std::path::PathBuf]) -> bool {
    provider != alondra_core::accounts::Provider::Claude
        || session.is_none_or(|session| claude_history::transcript_since(environment, session, directory, earlier).is_some())
}

/// Whether Claude keeps a transcript of the task's session, which it does from the first input it
/// reads, before it announces that the session opened: a host that ends in between never reports it.
/// Claude refuses to start a session it keeps a transcript of, so the next host resumes it.
pub(super) fn kept_by_claude(domain: &dyn Runtime, task: &TaskId, conversation: &Conversation) -> Result<bool, Failed> {
    let (provider, stamp) = {
        let read = domain.read();
        let state = read.state();
        let Some(stamp) = state.lifecycle_of(task).ok().and_then(|lifecycle| lifecycle.execution().map(|stamp| stamp.conversation().as_str().to_owned())) else { return Ok(false) };
        (state.tasks.get(task).map(|task| task.provider).unwrap_or_default(), stamp)
    };
    let Some(session) = (provider == alondra_core::accounts::Provider::Claude).then(|| session_of(domain, task, &stamp).ok()).flatten() else { return Ok(false) };
    let earlier = earlier_directories(domain, task, &conversation.directory)?;
    Ok(claude_history::transcript_since(&conversation.native_environment, &session, std::path::Path::new(&conversation.directory), &earlier).is_some())
}

/// The session the task's execution would resume, when its record names one.
fn session_known(domain: &Arc<dyn Runtime>, task: &TaskId) -> Option<String> {
    let conversation = domain.read().state().lifecycle_of(task).ok()?.execution()?.conversation().as_str().to_owned();
    session_of(&**domain, task, &conversation).ok()
}

/// Makes the task's folder again from its branch or its base, or whole where it is: then nothing of
/// it was lost and its session goes on.
fn recreate(domain: &Arc<dyn Runtime>, task: &TaskId, directory: &std::path::Path) -> Result<Option<FreshSessionCause>, LaunchError> {
    let slug = alondra_engine_ports::worktrees::slug(&task.0);
    let (runtime, folder, branch) = (Arc::clone(domain), directory.to_path_buf(), recorded_branch(domain, task, directory));
    let made = blocking(async move { runtime.ports().worktrees().recreate(&folder, &slug, branch.as_deref()).await })?;
    if made != Recreated::InPlace {
        log!("{task} had its work folder {} deleted: it was made again from {}", directory.display(), came_from(&made));
    }
    Ok(cause_of(made))
}

fn came_from(made: &Recreated) -> &str {
    match made {
        Recreated::FromBase(base) => base,
        _ => "its branch",
    }
}

fn cause_of(made: Recreated) -> Option<FreshSessionCause> {
    match made {
        Recreated::FromBranch => Some(FreshSessionCause::WorktreeRecreatedFromBranch),
        Recreated::FromBase(base) => Some(FreshSessionCause::WorktreeRecreatedFromBase { base }),
        Recreated::InPlace => None,
    }
}

/// The branch of the worktree `directory` is in, as the task recorded it.
fn recorded_branch(domain: &Arc<dyn Runtime>, task: &TaskId, directory: &std::path::Path) -> Option<String> {
    recorded(domain, task, directory)?.1
}

/// The worktree the task recorded that `directory` is in, and its branch.
fn recorded(domain: &Arc<dyn Runtime>, task: &TaskId, directory: &std::path::Path) -> Option<(String, Option<String>)> {
    let read = domain.read();
    let own = read.state().tasks.get(task)?;
    own.worktrees.iter().find(|(path, _)| directory.starts_with(path)).map(|(path, worktree)| (path.clone(), worktree.branch.clone()))
}

/// Gives the task a new folder in place of `lost`, which git cannot make again where it was, and
/// records it as the task's in place of that one. A new folder an earlier launch already made for it
/// is used again.
fn replace(domain: &Arc<dyn Runtime>, task: &TaskId, lost: &std::path::Path) -> Result<(String, FreshSessionCause), LaunchError> {
    let slug = alondra_engine_ports::worktrees::slug(&task.0);
    let replacement = format!("{slug}-reopened-");
    let earlier = domain.read().state().tasks.get(task).and_then(|own| own.open_worktrees().map(|(path, _)| path.clone())
        .find(|path| std::path::Path::new(path) != lost && stands(domain, std::path::Path::new(path))
            && std::path::Path::new(path).file_name().and_then(|name| name.to_str()).is_some_and(|name| name.starts_with(&replacement))));
    if let Some(earlier) = earlier {
        lock_folder(domain, task, std::path::Path::new(&earlier));
        return Ok((earlier, FreshSessionCause::WorktreeRecreatedFromBranch));
    }
    let root = alondra_daemon_engine_model::options::options_at(domain.home()).map_err(|error| LaunchError::Workspace(error.to_string()))?.worktrees_root;
    let was = recorded(domain, task, lost);
    let (runtime, folder, branch) = (Arc::clone(domain), lost.to_path_buf(), was.as_ref().and_then(|(_, branch)| branch.clone()));
    let (new, made, branch) = blocking(async move {
        let worktrees = runtime.ports().worktrees();
        let (new, made) = worktrees.replace(&folder, &slug, branch.as_deref(), root.as_ref()).await?;
        let branch = worktrees.branch_in(&new).await;
        Ok::<_, LaunchError>((new, made, branch))
    })?;
    let path = new.to_str().ok_or_else(|| LaunchError::Workspace("the worktree path is not valid UTF-8".into()))?.to_owned();
    let record = |command: Command| record(&**domain, command).map_err(|error| LaunchError::Workspace(error.to_string()));
    record(Command::RecordTaskWorktree { task_id: task.clone(), path: path.clone(), origin: alondra_domain_model::WorktreeOrigin::Task, branch })?;
    if let Some((was, _)) = was {
        record(Command::ReleaseTaskWorktree { task_id: task.clone(), path: was, end: alondra_domain_model::WorktreeEnd::Removed })?;
    }
    log!("{task} had its work folder {} deleted and git could not make it there again: it has a new one, {path}, from {}", lost.display(), came_from(&made));
    Ok((path, cause_of(made).unwrap_or(FreshSessionCause::WorktreeRecreatedFromBranch)))
}

/// Git that cannot make the task's folder again is the reason the task has no host, and says so on a
/// card of its own; a full disk is waited out.
fn not_made(task: &TaskId, directory: &std::path::Path, error: LaunchError) -> Failed {
    match error {
        LaunchError::Storage(why) => Failed::new(format!("the volume of its work folder is not available: {why}")),
        LaunchError::Remote(why) => Failed::new(format!("its work folder was deleted and the remote could not be asked for its branch: {why}")),
        error if error.ran_out_of_disk() => Failed { no_space: true, ..Failed::new(error.to_string()) },
        LaunchError::Workspace(why) => {
            log!("{task} had its work folder {} deleted and git could not make it again: {why}", directory.display());
            Failed { cause: Some(HostLostCause::WorktreeUnrecoverable { git: why.clone() }), ..Failed::new(format!("its work folder was deleted and git could not make it again: {why}")) }
        }
    }
}

/// Locks the folder of the open task, when it is a worktree, which a folder made by the version
/// before the lock is not.
fn lock_folder(domain: &Arc<dyn Runtime>, task: &TaskId, directory: &std::path::Path) {
    let slug = alondra_engine_ports::worktrees::slug(&task.0);
    let (runtime, folder) = (Arc::clone(domain), directory.to_path_buf());
    blocking(async move { runtime.ports().worktrees().lock(&folder, &slug).await });
}

fn record_cause(domain: &Arc<dyn Runtime>, scope: &AuthorityScope, task: &TaskId, cause: FreshSessionCause) -> Result<(), Failed> {
    let envelope = CommandEnvelope {
        protocol_version: PROTOCOL_VERSION,
        data_epoch: domain.state().data_epoch.clone(),
        command_id: format!("fresh-session-{task}-{}", alondra_foundation::random_hex(8)).as_str().into(),
        expected_revision: 0,
        command: Command::RecordFreshSession { task_id: task.clone(), cause },
    };
    domain.own(scope.clone(), |owner| owner.stage_command(&Actor::System, &envelope, Attached::None).map(drop)).map(drop)
        .map_err(|error| Failed { cause: untriable(&error), ..failed("recording why its session is new")(error) })
}

/// What becomes of a task whose host Alondra refused to launch for `refusal`, which every launch
/// with the same session meets again: never trying that launch again. The first such refusal asks
/// for the new session that carries the task's records over, with no card; while that change of
/// session holds the execution, another refusal at once asks for nothing more. A refusal in an
/// execution that has run no turn, such as that new session's own, leaves no session to try: the
/// cause its card names.
pub(super) fn launch_refused(domain: &dyn Runtime, task: &TaskId, host_state: &std::path::Path, refusal: LaunchRefusal) -> Failed {
    let cause = match refusal {
        LaunchRefusal::StartupDataEmpty => RefusedLaunchCause::StartupDataEmpty,
        LaunchRefusal::StartupDataTooLarge => RefusedLaunchCause::StartupDataTooLarge,
    };
    let why = format!("Alondra did not launch its host: {refusal}");
    let lock = domain.sdk_owners().recovery_lock(task);
    let _one_at_a_time = lock.lock_or_recover("the recovery of a task's session");
    if crate::provider_transition::holds_execution(domain, task) {
        return Failed::stepped_aside(format!("{why}; a new session already takes it over"));
    }
    if !domain.state().ran_a_turn(task) {
        log!("{task} has no host: {why}, in a session that ran no turn");
        return Failed { cause: Some(HostLostCause::LaunchRefusedAnew { cause }), ..Failed::new(format!("{why}, and its session ran no turn to start a new one from")) };
    }
    let scope = match AuthorityScope::new(domain.read().state().data_epoch.clone()) {
        Ok(scope) => scope,
        Err(error) => return Failed::new(format!("{why}; a new session could not be asked for: {error:?}")),
    };
    let fresh = FreshSessionCause::HostLaunchRefused { cause };
    match domain.own(scope, |owner| request_refresh(owner, domain, task, host_state.to_path_buf(), Anew::Fresh { cause: fresh.clone(), directory: None })) {
        Ok((id, _)) => {
            log!("{task} starts a new session ({id}), {} in a row, with its records: {why} ({})", new_session_number(domain, task), cause.key());
            Failed::stepped_aside(format!("{why}: a new session takes it over"))
        }
        Err(error) => unprepared(&format!("{why}; "), &error),
    }
}

/// What refused a new session when the same request is refused again: a model the account no longer
/// offers, and a task that had as many new sessions in a row as Alondra starts.
fn untriable(error: &StoreError) -> Option<HostLostCause> {
    match error {
        StoreError::Domain(error) if error.code == "model_unavailable" => Some(HostLostCause::ModelUnavailable),
        StoreError::Domain(error) if error.code == NEW_SESSIONS_RAN_OUT => Some(HostLostCause::NewSessionsRanOut),
        _ => None,
    }
}

/// Why no new session was asked for.
fn unprepared(context: &str, error: &StoreError) -> Failed {
    Failed { cause: untriable(error), ..Failed::new(format!("{context}its new session could not be prepared ({})", store_text(error))) }
}

/// Runs `work` to its end on a runtime of its own, from a thread of its own: the caller may be a
/// thread of the daemon's runtime that cannot drive it.
pub(super) fn blocking<T: Send + 'static>(work: impl std::future::Future<Output = T> + Send + 'static) -> T {
    let run = move || tokio::runtime::Builder::new_current_thread().enable_all().build().expect("a runtime for the check of a launch").block_on(work);
    clock::spawn_thread(run).join().unwrap_or_else(|panic| std::panic::resume_unwind(panic))
}
