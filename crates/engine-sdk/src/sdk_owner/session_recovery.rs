// implements: session-recovery
//! What a launch checks before any host starts for a task that has a session. A host that
//! resumes a session whose work folder or transcript is gone ends before Claude says anything,
//! and trying it again fails the same way, so the launch reads two facts first: the task's folder
//! is on disk, and Claude Code's transcript of the session was written from that folder. A
//! missing folder is made again; either loss starts a new session that takes over from the task's
//! records, and no card reaches the user.
use super::*;
use super::session_refresh::{Conversation, session_of};
use alondra_domain_model::{FreshSessionCause, HostLostCause, LaunchDecision, LaunchFacts, RefusedLaunchCause};
use alondra_engine_ports::agent_host::LaunchRefusal;
use alondra_engine_ports::claude_history;
use alondra_engine_ports::worktrees::{LaunchError, Recreated};
use crate::provider_transition::{Anew, ran_a_turn, request_refresh};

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
    let recreated = ensure_folder(domain, task, directory)?;
    let session = resumable.then(|| session_known(domain, task)).flatten();
    let claude_task = domain.read().state().tasks.get(task).is_some_and(|task| task.provider == alondra_core::accounts::Provider::Claude);
    let earlier = earlier_directories(&**domain, task, &conversation.directory)?;
    let facts = LaunchFacts {
        has_session: session.is_some(),
        recreated,
        cancelled: cancelled_in(domain, task),
        transcript_found: !claude_task || session.as_deref().is_none_or(|session| claude_history::transcript_since(&conversation.native_environment, session, directory, &earlier).is_some()),
    };
    let LaunchDecision::Fresh(cause) = facts.decision() else { return Ok(Launch::Resumes) };
    if !ran_a_turn(&domain.state(), task) {
        log!("{task} starts a new session: {}; it has no turn to hand over", cause.key());
        record_cause(domain, scope, task, cause)?;
        return Ok(Launch::StartsAnew);
    }
    let requested = domain.own(scope.clone(), |owner| {
        let requested = request_refresh(owner, domain.home(), task, host_state.to_path_buf(), Anew::Fresh(cause.clone()))?;
        if let Some(proof) = ended().filter(|proof| proof.state_dir() == host_state) {
            crate::provider_transition::keep_fence(&**domain, &requested, proof);
        }
        Ok(requested)
    });
    match requested {
        Ok((id, _)) => {
            log!("{task} starts a new session ({id}) with its records instead of resuming its session: {}", cause.key());
            Err(Failed::stepped_aside(format!("its session cannot open ({}): a new one takes it over", cause.key())))
        }
        Err(error) => Err(Failed::new(format!("its new session could not be prepared ({})", store_text(&error)))),
    }
}

/// Makes the folder of the task again when it is gone or is no longer a worktree, and locks it while the task is open: what
/// every launch needs, also one that carries the session on in another account. What made it again
/// is returned when it did.
fn ensure_folder(domain: &Arc<dyn Runtime>, task: &TaskId, directory: &std::path::Path) -> Result<Option<FreshSessionCause>, Failed> {
    let (runtime, id) = (Arc::clone(domain), task.clone());
    let from_base = blocking(async move { runtime.engine().restore_idle_worktrees(&id).await })
        .map_err(|error| not_restored(task, directory, error))?;
    if stands(domain, directory) {
        lock_folder(domain, task, directory);
        return Ok(from_base.map(|base| FreshSessionCause::WorktreeRecreatedFromBase { base }));
    }
    recreate(domain, task, directory)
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
    ensure_folder(domain, task, directory).map(drop)
}

/// Why a new session was asked for in place of the session the task's execution would resume and
/// cancelled before any host started in it, while the task is still in that session.
fn cancelled_in(domain: &Arc<dyn Runtime>, task: &TaskId) -> Option<FreshSessionCause> {
    let read = domain.read();
    let state = read.state();
    let current = state.lifecycle_of(task).ok()?.execution()?.conversation().as_str().to_owned();
    state.tasks.get(task)?.cancelled_new_session.as_ref().filter(|cancelled| cancelled.conversation == current).map(|cancelled| cancelled.cause.clone())
}

/// The session the task's execution would resume, when its record names one.
fn session_known(domain: &Arc<dyn Runtime>, task: &TaskId) -> Option<String> {
    let conversation = domain.read().state().lifecycle_of(task).ok()?.execution()?.conversation().as_str().to_owned();
    session_of(&**domain, task, &conversation).ok()
}

/// Makes the task's folder again from its branch or its base, or whole where it is: then nothing of
/// it was lost and its session goes on.
fn recreate(domain: &Arc<dyn Runtime>, task: &TaskId, directory: &std::path::Path) -> Result<Option<FreshSessionCause>, Failed> {
    let slug = alondra_engine_ports::worktrees::slug(&task.0);
    let (runtime, folder) = (Arc::clone(domain), directory.to_path_buf());
    let made = blocking(async move { runtime.ports().worktrees().recreate(&folder, &slug, None).await });
    match made {
        Ok(Recreated::FromBranch) => {
            log!("{task} had its work folder {} deleted: it was made again from its branch", directory.display());
            Ok(Some(FreshSessionCause::WorktreeRecreatedFromBranch))
        }
        Ok(Recreated::FromBase(base)) => {
            log!("{task} had its work folder {} and its branch deleted: it was made again from {base}", directory.display());
            Ok(Some(FreshSessionCause::WorktreeRecreatedFromBase { base }))
        }
        Ok(Recreated::InPlace) => Ok(None),
        Err(error) => Err(not_made(task, directory, error)),
    }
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
    domain.own(scope.clone(), |owner| owner.stage_command(&Actor::System, &envelope, Attached::None).map(drop)).map(drop).map_err(failed("recording why its session is new"))
}

/// Asks, from the owner of a task whose host never started in the session it resumed, for the new
/// session that carries the task's records over, so the next hosts start where Claude can. False
/// when it cannot be prepared: the owner then gives up as before.
pub(super) fn never_started(domain: &dyn Runtime, task: &TaskId, host_state: &std::path::Path) -> bool {
    let scope = match AuthorityScope::new(domain.read().state().data_epoch.clone()) {
        Ok(scope) => scope,
        Err(error) => {
            log!("{task} cannot start a new session: {error:?}");
            return false;
        }
    };
    let cause = FreshSessionCause::ResumedSessionNeverStarted;
    match domain.own(scope, |owner| request_refresh(owner, domain.home(), task, host_state.to_path_buf(), Anew::Fresh(cause.clone()))) {
        Ok((id, _)) => {
            log!("{task} starts a new session ({id}): Claude did not start in the session its hosts resumed");
            true
        }
        Err(error) => {
            log!("{task} cannot start a new session ({}): its hosts give up", store_text(&error));
            false
        }
    }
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
    if !ran_a_turn(&domain.state(), task) {
        log!("{task} has no host: {why}, in a session that ran no turn");
        return Failed { cause: Some(HostLostCause::LaunchRefusedAnew { cause }), ..Failed::new(format!("{why}, and its session ran no turn to start a new one from")) };
    }
    let scope = match AuthorityScope::new(domain.read().state().data_epoch.clone()) {
        Ok(scope) => scope,
        Err(error) => return Failed::new(format!("{why}; a new session could not be asked for: {error:?}")),
    };
    let fresh = FreshSessionCause::HostLaunchRefused { cause };
    match domain.own(scope, |owner| request_refresh(owner, domain.home(), task, host_state.to_path_buf(), Anew::Fresh(fresh.clone()))) {
        Ok((id, _)) => {
            log!("{task} starts a new session ({id}) with its records: {why} ({})", cause.key());
            Failed::stepped_aside(format!("{why}: a new session takes it over"))
        }
        Err(error) => Failed::new(format!("{why}; its new session could not be prepared ({})", store_text(&error))),
    }
}

/// Runs `work` to its end on a runtime of its own, from a thread of its own: the caller may be a
/// thread of the daemon's runtime that cannot drive it.
pub(super) fn blocking<T: Send + 'static>(work: impl std::future::Future<Output = T> + Send + 'static) -> T {
    let run = move || tokio::runtime::Builder::new_current_thread().enable_all().build().expect("a runtime for the check of a launch").block_on(work);
    clock::spawn_thread(run).join().unwrap_or_else(|panic| std::panic::resume_unwind(panic))
}
