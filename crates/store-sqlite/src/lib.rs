// implements: task-flow
//! Relational authority for domain v2. The legacy event store remains technical
//! evidence only; these rows are never reconstructed by legacy event replay.
pub use alondra_engine_ports::journal::{generation_provider, schedule_command, Attached, AutoLaunch, AutoLaunchReason, AutoLaunchState, BatchOwner, Commit, DeliveryClaim, DeliveryEvidence, DeliveryEvidenceItem, HistoryStep, PostMergeCheck, QueuedLaunch, RequestLaunch, StoreError, TaskClosing, TransportIdentity, UserPushHistory};
#[macro_use]
extern crate alondra_foundation;
use alondra_daemon_support::{locks, save};
use alondra_daemon_engine_model::options;
#[cfg(test)]
#[path = "../../test_support.rs"]
mod test_support;
#[cfg(test)]
#[path = "../../finished_history.rs"]
mod finished_history;
pub mod testing;

use crate::locks::Poisonable as _;
use alondra_engine_ports::journal::canonical;
pub mod wording;
mod command;
mod connection;
mod read_changes;
pub use read_changes::{ReadChange, ReadCursor, ReadDelta};
pub mod live_read_trace;
mod owner;
mod discarded_observations;
mod edit_notices;
mod finished_work;
pub use discarded_observations::{AdapterRefusal, DiscardReason};
pub use owner::{OwnerTransaction, Preparer, StagedOutcome};
pub use owner::{Refuse, carried_refusal, refuse_next};
pub mod model_metrics;
mod codex_metrics;
pub mod estimates;
mod antigravity_metrics;
pub mod metrics_fold;
mod sdd_record;
mod metrics;
mod lifecycle_migration;
mod account_move;
pub mod provider_transition;
pub use account_move::{AccountMove, Plan as AccountMovePlan, Step as AccountMoveStep};
mod repository;
mod typed_cards;
pub mod database_check;
pub mod domain_database_migration;
mod journal;
mod recovery_copies;
pub use journal::Sqlite;
pub use journal::AsSqlite;
mod provider_accounts;
mod pr_adoption;
pub mod provider_settings;
mod task_context;
pub mod batch_effects;
mod batch_recovery;
pub mod retention;
pub mod history_summary;
pub(crate) mod worktree_moves;

use alondra_domain_model::*;
use anyhow::{Context, Result, ensure};
use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::path::Path;
use std::sync::Arc;

pub use alondra_engine_ports::journal::{ORCHESTRATOR_MESSAGE_TTL_MS, PREVIOUS_SCHEMA_VERSION, SCHEMA_VERSION};
const APPLICATION_ID: i64 = 0x414c4432;
const SCHEDULE_LAUNCH_TRANSITION: &str = include_str!("../../domain-store-schema/schedule_launch_transition.sql");
const SCHEMA: &str = concat!(
    include_str!("../../domain-store-schema/schema.sql"),
    include_str!("../../domain-store-schema/schedule_launch_transition.sql")
);
/// Created on every open instead of with the schema, so a store made before models were recorded
/// gains it without being moved aside.
const TASK_MODELS: &str = "CREATE TABLE IF NOT EXISTS task_models(task_id TEXT PRIMARY KEY REFERENCES tasks(id), model TEXT NOT NULL CHECK(length(model)>0), chosen_by TEXT NOT NULL CHECK(chosen_by IN('orchestrator','user')));";
/// The provider account each Task's current execution runs on, when it is not the provider's own
/// sign-in; created on every open like task_models.
const TASK_ACCOUNTS: &str = "CREATE TABLE IF NOT EXISTS task_accounts(task_id TEXT PRIMARY KEY REFERENCES tasks(id), account TEXT NOT NULL CHECK(length(account)>0));";
/// What GitHub last said of merging each PR, for the head it names; created on every open like task_models.
const BRANCH_REFRESHES: &str = "CREATE TABLE IF NOT EXISTS branch_refreshes(pr_id TEXT PRIMARY KEY, from_head TEXT NOT NULL CHECK(length(from_head)>0), to_head TEXT NOT NULL CHECK(length(to_head)>0), state TEXT NOT NULL CHECK(state IN ('planned','pushed','settled','dropped')));";
const MERGE_VERDICTS: &str = "CREATE TABLE IF NOT EXISTS merge_verdicts(pr_id TEXT PRIMARY KEY, head TEXT NOT NULL CHECK(length(head)>0), verdict TEXT NOT NULL CHECK(json_valid(verdict)));";
/// The checks of each PR as last read for the head they name, and whether its node was told that they
/// finished; created on every open like task_models.
const PR_CHECKS: &str = "CREATE TABLE IF NOT EXISTS pr_checks(pr_id TEXT PRIMARY KEY, head TEXT NOT NULL CHECK(length(head)>0), checks TEXT NOT NULL CHECK(json_valid(checks)));";
const TASK_USER_INPUTS: &str = "CREATE TABLE IF NOT EXISTS task_user_inputs(task_id TEXT PRIMARY KEY REFERENCES tasks(id), inputs TEXT NOT NULL CHECK(json_valid(inputs)));";
/// The project each Task belongs to, set when it was created; created on every open like task_models.
/// The task each task carries on, in the same request.
/// The revision that created each Task, kept beside it; a Task without a row was created before
/// it was recorded and reads as revision 0.
const TASK_CREATIONS: &str = "CREATE TABLE IF NOT EXISTS task_creations(task_id TEXT PRIMARY KEY REFERENCES tasks(id), revision INTEGER NOT NULL CHECK(revision>0));";
/// The open Task each closed Request was folded into, kept beside it.
const REQUEST_FOLDS: &str = "CREATE TABLE IF NOT EXISTS request_folds(request_id TEXT PRIMARY KEY REFERENCES requests(id), task_id TEXT NOT NULL REFERENCES tasks(id));";
/// Since when the orchestrator's batches fail: the time from then on does not age its messages.
const ORCHESTRATOR_HOLD: &str = "CREATE TABLE IF NOT EXISTS orchestrator_hold(singleton INTEGER PRIMARY KEY CHECK(singleton=1), since INTEGER NOT NULL);";
/// The revision the orchestrator's current batch started from.
const ORCHESTRATOR_BATCH: &str = "CREATE TABLE IF NOT EXISTS orchestrator_batch(singleton INTEGER PRIMARY KEY CHECK(singleton=1), base INTEGER NOT NULL CHECK(base>0));";
pub(crate) const TASK_CONTINUATIONS: &str = "CREATE TABLE IF NOT EXISTS task_continuations(task_id TEXT PRIMARY KEY REFERENCES tasks(id), continues TEXT NOT NULL REFERENCES tasks(id));";
const TASK_ABSORPTIONS: &str = "CREATE TABLE IF NOT EXISTS task_absorptions(task_id TEXT PRIMARY KEY REFERENCES tasks(id), into_task TEXT NOT NULL REFERENCES tasks(id), CHECK(task_id<>into_task));";
const TASK_PROJECTS: &str = "CREATE TABLE IF NOT EXISTS task_projects(task_id TEXT PRIMARY KEY REFERENCES tasks(id), project TEXT NOT NULL CHECK(length(trim(project))>0));";
/// The head branch GitHub names for each pull request, by which a task's worktrees made without
/// Alondra are found. Kept outside the domain state, like task_models.
const PR_BRANCHES: &str = "CREATE TABLE IF NOT EXISTS pr_branches(pr_id TEXT PRIMARY KEY, branch TEXT NOT NULL);";
const MODEL_METRICS: &str = include_str!("model_metrics.sql");
/// How many turn ends in a row Alondra held back for a Task, since its node last delivered or
/// asked (`marker`, the order of that card). Kept outside the domain state, like task_models.
/// Domains written before the node machine kept a `connected` flag per agent. A connected agent
/// was at work; one with an open task lost its session and waits to be brought back; the rest are
/// closed. The first
/// listing of real sessions after the daemon starts corrects what the flag got wrong.
const AGENT_PHASES: &str = "ALTER TABLE agents ADD COLUMN phase TEXT NOT NULL DEFAULT '{\"kind\":\"closed\"}' CHECK(json_valid(phase) AND json_type(phase,'$.kind')='text');\
ALTER TABLE agents ADD COLUMN since INTEGER NOT NULL DEFAULT 0;\
UPDATE agents SET phase=CASE WHEN connected=1 THEN '{\"kind\":\"working\"}' \
 WHEN EXISTS(SELECT 1 FROM tasks t WHERE t.agent_id=agents.id AND t.archived=0 AND t.state NOT IN('done','cancelled')) THEN '{\"kind\":\"lost\"}' \
 ELSE '{\"kind\":\"closed\"}' END;\
ALTER TABLE agents DROP COLUMN connected;";
/// The turns of a node a Claude API error ended in a row, the first and the last, and the card that
/// asks the user once Alondra stops sending it back by itself. Kept outside the domain state.
const API_FAILURES: &str = "CREATE TABLE IF NOT EXISTS api_failures(agent_id TEXT PRIMARY KEY, failures INTEGER NOT NULL CHECK(failures BETWEEN 0 AND 255), first_at INTEGER NOT NULL, last_at INTEGER NOT NULL, card TEXT);";
/// The rules «allow always» added to a repo's local settings on this Mac, one per settings file
/// and rule, and whether the file still has them. Kept outside the domain state: the file is the
/// truth, this only remembers which of its rules came from Alondra and from which card.
const ALLOWED_RULES: &str = "CREATE TABLE IF NOT EXISTS allowed_rules(id INTEGER PRIMARY KEY, repo TEXT NOT NULL, settings TEXT NOT NULL, rule TEXT NOT NULL, added_at INTEGER NOT NULL, task_id TEXT, interaction_id TEXT NOT NULL, machine TEXT NOT NULL, state TEXT NOT NULL CHECK(state IN('pending','active','missing','removed')), UNIQUE(settings, rule));";
/// The provider accounts as the daemon last saw them with their session reserve, and what each
/// account last said of its usage, which anchors the day's pace across restarts.
const ACCOUNTS: &str = "CREATE TABLE IF NOT EXISTS accounts(singleton INTEGER PRIMARY KEY CHECK(singleton=1), accounts TEXT NOT NULL CHECK(json_valid(accounts)), reserve INTEGER NOT NULL CHECK(reserve BETWEEN 1 AND 10000));\
CREATE TABLE IF NOT EXISTS account_usage(provider TEXT NOT NULL, account TEXT NOT NULL, usage TEXT NOT NULL CHECK(json_valid(usage)), PRIMARY KEY(provider, account));\
CREATE TABLE IF NOT EXISTS account_distribution(singleton INTEGER PRIMARY KEY CHECK(singleton=1), policy TEXT NOT NULL CHECK(policy IN('margin','chain')), move_when_exhausted INTEGER NOT NULL CHECK(move_when_exhausted IN(0,1)));";
/// How this Mac merges PRs, as the user set it in Settings; no row is the default, squash.
const MERGE_METHOD: &str = "CREATE TABLE IF NOT EXISTS merge_method(singleton INTEGER PRIMARY KEY CHECK(singleton=1), method TEXT NOT NULL CHECK(method IN('squash','merge','rebase')));";
const DISK_ROOM: &str = "CREATE TABLE IF NOT EXISTS disk_room(singleton INTEGER PRIMARY KEY CHECK(singleton=1), short INTEGER NOT NULL CHECK(short IN(0,1)));";
/// How nodes bring their PR's base into their branch, as the user set it in Settings; no row is the default, rebase.
const BRANCH_UPDATE: &str = "CREATE TABLE IF NOT EXISTS branch_update(singleton INTEGER PRIMARY KEY CHECK(singleton=1), method TEXT NOT NULL CHECK(method IN('rebase','merge')));";
/// What each node said last as a turn of it ended; created on every open like task_models.
const NODE_LAST_WORDS: &str = "CREATE TABLE IF NOT EXISTS node_last_words(agent_id TEXT PRIMARY KEY REFERENCES agents(id), text TEXT NOT NULL);";
/// Domains written before no node could rest unheard kept such nodes `stopped`: what moved them
/// last is taken to be on its way to them, and two idle listings later their last words reach
/// the user in a card.
const STOPPED_NODES: &str = "UPDATE agents SET phase='{\"kind\":\"resuming\"}' WHERE json_extract(phase,'$.kind')='stopped';";
/// The turn ends Alondra held back for the sessions of the Claude Code mod; nothing writes it since.
const STOP_BLOCKS: &str = "DROP TABLE IF EXISTS stop_blocks;";
/// The moves of `claude --bg` nodes to the Agent SDK an earlier release journaled; no node runs there any more.
const SDK_HANDOVER_STEPS: &str = "DROP TABLE IF EXISTS sdk_handover_steps;";
/// What became of a task's node, kept beside the task; created on every open like task_models.
const TASK_WRAP_UPS: &str = "CREATE TABLE IF NOT EXISTS task_wrap_ups(\
 task_id TEXT PRIMARY KEY REFERENCES tasks(id),\
 asked_at INTEGER CHECK(asked_at IS NULL OR asked_at BETWEEN 0 AND 9007199254740991),\
 cleaned_at INTEGER CHECK(cleaned_at IS NULL OR cleaned_at BETWEEN 0 AND 9007199254740991),\
 close_cancelled INTEGER NOT NULL CHECK(close_cancelled IN(0,1)),\
 node_end TEXT CHECK(node_end IS NULL OR node_end IN('closed','gone','kept_by_user','users_own')));";
/// What a task relates to beyond its dependencies, and its verdict on the tasks it blocks, kept
/// beside the task; created on every open like task_wrap_ups.
const TASK_RELATIONS: &str = "CREATE TABLE IF NOT EXISTS task_relations(\
 task_id TEXT PRIMARY KEY REFERENCES tasks(id),\
 delivered_dependencies TEXT NOT NULL CHECK(json_valid(delivered_dependencies)),\
 blocks TEXT NOT NULL CHECK(json_valid(blocks)),\
 verdict TEXT CHECK(verdict IS NULL OR json_valid(verdict)),\
 review_rounds INTEGER NOT NULL CHECK(review_rounds BETWEEN 0 AND 255),\
 later_prs TEXT NOT NULL DEFAULT '[]' CHECK(json_valid(later_prs)),\
 opened_prs TEXT NOT NULL DEFAULT '[]' CHECK(json_valid(opened_prs)));";
/// Versions up to 0.3.109 kept the waits a node declared apart from the dependencies of its task.
const DECLARED_WAITS_ARE_DEPENDENCIES: &str = "INSERT OR IGNORE INTO task_dependencies(task_id,depends_on_id) \
 SELECT w.task_id,target.value FROM task_waits w, json_each(w.targets) target \
 JOIN tasks t ON t.id=w.task_id JOIN tasks d ON d.id=target.value \
 WHERE t.state NOT IN('done','cancelled') AND t.id<>d.id \
 AND NOT EXISTS(SELECT 1 FROM json_each(w.ended) e WHERE e.key=target.value); \
 UPDATE task_waits SET targets='[]' WHERE targets<>'[]';";
const TASK_WAITS: &str = "CREATE TABLE IF NOT EXISTS task_waits(\
 task_id TEXT PRIMARY KEY REFERENCES tasks(id),\
 targets TEXT NOT NULL CHECK(json_valid(targets)),\
 ended TEXT NOT NULL CHECK(json_valid(ended)));";
/// The commands each task's node handed Alondra with `run_command`.
const TASK_COMMAND_RUNS: &str = "CREATE TABLE IF NOT EXISTS task_command_runs(\
 task_id TEXT PRIMARY KEY REFERENCES tasks(id),\
 runs TEXT NOT NULL CHECK(json_valid(runs)));";
/// The wait of each task whose delivery GitHub's rate limit held back.
const TASK_GITHUB_WAITS: &str = "CREATE TABLE IF NOT EXISTS task_github_waits(\
 task_id TEXT PRIMARY KEY REFERENCES tasks(id),\
 wait TEXT NOT NULL CHECK(json_valid(wait)));";
/// The Requests sent as maintenance messages, kept beside them; created on every open like
/// task_relations.
const ORCHESTRATOR_SESSION: &str = "CREATE TABLE IF NOT EXISTS orchestrator_session(\
 singleton INTEGER PRIMARY KEY CHECK(singleton=1),\
 session_id TEXT NOT NULL CHECK(length(session_id)>0));";
const ORCHESTRATOR_DELIVERIES: &str = "CREATE TABLE IF NOT EXISTS orchestrator_deliveries(\
 attempt_id INTEGER PRIMARY KEY REFERENCES delivery_attempts(id),\
 session_id TEXT NOT NULL CHECK(length(session_id)>0));";
const MAINTENANCE_REQUESTS: &str = "CREATE TABLE IF NOT EXISTS maintenance_requests(request_id TEXT PRIMARY KEY REFERENCES requests(id));";
/// The closed Requests without Tasks the user cleared from the completed work; created on every
/// open like maintenance_requests.
const CLEARED_REQUESTS: &str = "CREATE TABLE IF NOT EXISTS cleared_requests(request_id TEXT PRIMARY KEY REFERENCES requests(id));";
/// Who raised each Request the user did not, kept beside them; created on every open like
/// maintenance_requests. A Request without a row is the user's, as every one from before it.
const REQUEST_ORIGINS: &str = "CREATE TABLE IF NOT EXISTS request_origins(\
 request_id TEXT PRIMARY KEY REFERENCES requests(id),\
 origin TEXT NOT NULL CHECK(json_valid(origin)));";
const REQUEST_CARD_REPLIES: &str = "CREATE TABLE IF NOT EXISTS request_card_replies(\
 request_id TEXT PRIMARY KEY REFERENCES requests(id),\
 reference TEXT NOT NULL CHECK(json_valid(reference)));";
/// The Requests sent as messages to the orchestrator, kept beside them; created on every open like
/// task_relations. When it is first created, the messages from before it are the maintenance ones and
/// those with the `request-` + 32 hex id that only the orchestrator message route makes.
const MESSAGE_REQUESTS: &str = "CREATE TABLE IF NOT EXISTS message_requests(request_id TEXT PRIMARY KEY REFERENCES requests(id));";
const MESSAGE_REQUESTS_BEFORE: &str = "INSERT OR IGNORE INTO message_requests(request_id) \
 SELECT request_id FROM maintenance_requests UNION \
 SELECT id FROM requests WHERE length(id)=40 AND substr(id,1,8)='request-' AND substr(id,9) NOT GLOB '*[^0-9a-f]*';";
/// What a node says it still does after its PR merged, kept beside the task's wrap-up; created on
/// every open like task_relations.
const TASK_POST_MERGE_WORK: &str = "CREATE TABLE IF NOT EXISTS task_post_merge_work(\
 task_id TEXT PRIMARY KEY REFERENCES tasks(id),\
 reason TEXT NOT NULL,\
 declared_at INTEGER NOT NULL CHECK(declared_at BETWEEN 0 AND 9007199254740991));";
/// The work after the merge a node declared that a turn begun since then marks, kept beside it;
/// created on every open like task_relations.
const TASK_POST_MERGE_TURNS: &str = "CREATE TABLE IF NOT EXISTS task_post_merge_turns(\
 task_id TEXT PRIMARY KEY REFERENCES task_post_merge_work(task_id));";
/// Worktrees a provider reported while git could not run, to be checked again; created on every
/// open like task_relations.
const TASK_UNCHECKED_WORKTREES: &str = "CREATE TABLE IF NOT EXISTS task_unchecked_worktrees(\
 task_id TEXT NOT NULL, path TEXT NOT NULL, origin TEXT NOT NULL CHECK(json_valid(origin)), branch TEXT,\
 PRIMARY KEY(task_id,path));";
/// The pull requests whose merge ended a task, kept beside its wrap-up.
const TASK_MERGED_ENDS: &str = "CREATE TABLE IF NOT EXISTS task_merged_ends(task_id TEXT PRIMARY KEY REFERENCES tasks(id), pull_requests TEXT NOT NULL);";
/// The points of its approved plan the user closed a task without, kept beside its wrap-up;
/// created on every open like task_relations.
const TASK_UNDONE_POINTS: &str = "CREATE TABLE IF NOT EXISTS task_undone_points(task_id TEXT PRIMARY KEY REFERENCES tasks(id), points TEXT NOT NULL CHECK(json_valid(points)));";
/// How the node's turns went since Alondra asked it to clean up, kept beside the task's wrap-up;
/// created on every open like task_relations.
const TASK_CLEANUP_TURNS: &str = "CREATE TABLE IF NOT EXISTS task_cleanup_turns(\
 task_id TEXT PRIMARY KEY REFERENCES tasks(id),\
 turn TEXT NOT NULL CHECK(turn IN('began','rested')));";
/// A task's priority other than Normal, kept beside the task; created on every open like task_relations.
const TASK_PRIORITIES: &str = "CREATE TABLE IF NOT EXISTS task_priorities(\
 task_id TEXT PRIMARY KEY REFERENCES tasks(id),\
 priority TEXT NOT NULL CHECK(priority IN('high','normal','low')));";
/// Since when the user holds a task in the queue before it starts, kept beside the task; created on
/// every open like task_relations.
const TASK_QUEUE_PAUSES: &str = "CREATE TABLE IF NOT EXISTS task_queue_pauses(\
 task_id TEXT PRIMARY KEY REFERENCES tasks(id),\
 since INTEGER NOT NULL);";
/// The host of a task and the turn it waits for in the gate, kept beside the task;
/// created on every open like task_relations.
const TASK_SLOTS: &str = "CREATE TABLE IF NOT EXISTS task_slots(\
 task_id TEXT PRIMARY KEY REFERENCES tasks(id),\
 slot TEXT NOT NULL);";
/// The hosts of a task that failed since one of them last gave a result; created on every open like
/// task_relations.
const TASK_HOST_FAILURES: &str = "CREATE TABLE IF NOT EXISTS task_host_failures(\
 task_id TEXT PRIMARY KEY REFERENCES tasks(id),\
 failures TEXT NOT NULL);";
/// How many times a task's node stopped since the task last moved on, and how the task closed
/// when it kept stopping; created on every open like task_relations.
const TASK_STALLS: &str = "CREATE TABLE IF NOT EXISTS task_stalls(\
 task_id TEXT PRIMARY KEY REFERENCES tasks(id),\
 stalls INTEGER NOT NULL,\
 closing TEXT);";
/// What Alondra still does with the open pull request of a task closed while it was open;
/// created on every open like task_relations.
const TASK_OPEN_PRS: &str = "CREATE TABLE IF NOT EXISTS task_open_prs(\
 task_id TEXT PRIMARY KEY REFERENCES tasks(id),\
 pending TEXT NOT NULL);";
/// The node a task lost while it still had work left, written with the release: who starts its
/// next node and where.
const TASK_RELEASED_NODES: &str = "CREATE TABLE IF NOT EXISTS task_released_nodes(\
 task_id TEXT PRIMARY KEY REFERENCES tasks(id),\
 node TEXT NOT NULL CHECK(json_valid(node)));";
/// Each task's stages, the plans the user approved and the executions it had, with the role of
/// each; a task without a row ran before stages existed and reads as a single execution.
const TASK_STAGES: &str = "CREATE TABLE IF NOT EXISTS task_stages(\
 task_id TEXT PRIMARY KEY REFERENCES tasks(id),\
 stages TEXT NOT NULL CHECK(json_valid(stages)));";
/// Each task's specs: the proposal of its plan, what the user approved, every change since and
/// the user's answers on lasting decisions; a task without a row has none.
const TASK_SPECS: &str = "CREATE TABLE IF NOT EXISTS task_specs(\
 task_id TEXT PRIMARY KEY REFERENCES tasks(id),\
 specs TEXT NOT NULL CHECK(json_valid(specs)));";
/// Each task's validation: every round a validator checked its work in and what it recorded, each
/// at its fingerprint; a task without a row was never validated.
const TASK_VALIDATIONS: &str = "CREATE TABLE IF NOT EXISTS task_validations(\
 task_id TEXT PRIMARY KEY REFERENCES tasks(id),\
 validation TEXT NOT NULL CHECK(json_valid(validation)));";
/// Each task's scope, the points of the last plan the user approved, and the points each final
/// delivery marked done; created on every open like task_relations.
const TASK_CHECKLISTS: &str = "CREATE TABLE IF NOT EXISTS task_checklists(\
 task_id TEXT PRIMARY KEY REFERENCES tasks(id),\
 plan_interaction_id TEXT NOT NULL REFERENCES interactions(id),\
 items TEXT NOT NULL CHECK(json_valid(items)));\
 CREATE TABLE IF NOT EXISTS delivery_checklists(\
 interaction_id TEXT PRIMARY KEY REFERENCES interactions(id),\
 marks TEXT NOT NULL CHECK(json_valid(marks)));";
/// The Requests made by approving the plan a final result proposed, and where each came from.
const REQUEST_PLANS: &str = "CREATE TABLE IF NOT EXISTS request_plans(\
 request_id TEXT PRIMARY KEY REFERENCES requests(id),\
 task_id TEXT NOT NULL REFERENCES tasks(id),\
 presentation_id TEXT NOT NULL REFERENCES interactions(id));";
/// The user's decisions that held dependent tasks until the orchestrator reviewed their plans,
/// each with its dependents and how each was settled; created on every open like request_plans.
const PLAN_REVIEWS: &str = "CREATE TABLE IF NOT EXISTS plan_reviews(\
 interaction_id TEXT PRIMARY KEY REFERENCES interactions(id),\
 review TEXT NOT NULL CHECK(json_valid(review)));";
/// Launches waiting at the gate for a free slot (not domain state): what to launch, who asked and
/// since when.
const LAUNCH_QUEUE: &str = "CREATE TABLE IF NOT EXISTS launch_queue(\
 task_id TEXT PRIMARY KEY,\
 body TEXT NOT NULL CHECK(json_valid(body)),\
 origin TEXT NOT NULL,\
 enqueued_at INTEGER NOT NULL);";
/// The closer's own bookkeeping (not domain state): when it first saw a task due for closing, its
/// failures and the card it raised.
const TASK_CLOSINGS: &str = "CREATE TABLE IF NOT EXISTS task_closings(\
 task_id TEXT PRIMARY KEY REFERENCES tasks(id),\
 since INTEGER NOT NULL,\
 failures INTEGER NOT NULL DEFAULT 0 CHECK(failures>=0),\
 last_error TEXT,\
 next_attempt INTEGER NOT NULL DEFAULT 0,\
 attempted_cleaned_at INTEGER,\
 rm_started_at INTEGER,\
 ready_since INTEGER,\
 problem_id TEXT);";
/// The watch an earlier closer kept over work a node declared after the merge (not domain state).
/// Nothing writes it any more: it is read only to withdraw the card it raised, then forgotten.
const POST_MERGE_CHECKS: &str = "CREATE TABLE IF NOT EXISTS post_merge_checks(\
 task_id TEXT PRIMARY KEY REFERENCES tasks(id),\
 declared_at INTEGER NOT NULL,\
 since INTEGER NOT NULL,\
 asked_at INTEGER,\
 problem_id TEXT,\
 close_now INTEGER NOT NULL DEFAULT 0 CHECK(close_now IN(0,1)));";
const TASK_CLOSING_SELECT_ONE: &str = "SELECT task_id,since,failures,last_error,next_attempt,attempted_cleaned_at,rm_started_at,problem_id,ready_since FROM task_closings WHERE task_id=?1";
const TASK_CLOSING_SELECT_ALL: &str = "SELECT task_id,since,failures,last_error,next_attempt,attempted_cleaned_at,rm_started_at,problem_id,ready_since FROM task_closings ORDER BY task_id";



/// How Alondra starts a task by itself, given with the task and stored with it.
const TASK_LAUNCH_PLANS: &str = "CREATE TABLE IF NOT EXISTS task_launch_plans(\
 task_id TEXT PRIMARY KEY REFERENCES tasks(id),\
 plan TEXT NOT NULL CHECK(json_valid(plan)),\
 role TEXT CHECK(role IS NULL OR role IN('design','implementation','review')),\
 at INTEGER NOT NULL);";
/// One automatic launch per task ever: the row is the claim, written before `claude` runs.
const AUTO_LAUNCHES: &str = "CREATE TABLE IF NOT EXISTS auto_launches(\
 task_id TEXT PRIMARY KEY REFERENCES tasks(id),\
 state TEXT NOT NULL CHECK(state IN('launching','launched','blocked')),\
 reason TEXT CHECK(reason IS NULL OR reason IN('usage_exhausted','workspace_untrusted','no_plan','launch_failed')),\
 detail TEXT,\
 at INTEGER NOT NULL);";
/// A start that failed and that Alondra tries again by itself: how many times so far and when next.
const START_RETRIES: &str = "CREATE TABLE IF NOT EXISTS start_retries(\
 task_id TEXT PRIMARY KEY REFERENCES tasks(id),\
 attempts INTEGER NOT NULL CHECK(attempts > 0),\
 retry_at INTEGER NOT NULL);";
/// Why the last launch of a task that has not started was refused, whoever asked for it, so its
/// state says it. `detail` is the folder Claude Code does not trust, or the error.
const LAUNCH_REFUSALS: &str = "CREATE TABLE IF NOT EXISTS launch_refusals(\
 task_id TEXT PRIMARY KEY REFERENCES tasks(id),\
 reason TEXT NOT NULL CHECK(reason IN('usage_exhausted','disk_low','workspace_untrusted','launch_failed','worktrees_unavailable')),\
 detail TEXT,\
 at INTEGER NOT NULL);";
/// The worktree a node took over from the node it replaced: Alondra may delete it with the node,
/// as it may the worktree Claude Code made for a node, never a folder it was only launched in.
const INHERITED_WORKTREES: &str = "CREATE TABLE IF NOT EXISTS inherited_worktrees(\
 agent_id TEXT PRIMARY KEY CHECK(length(agent_id)>0),\
 dir TEXT NOT NULL CHECK(length(dir)>0),\
 from_agent TEXT NOT NULL,\
 at INTEGER NOT NULL);";
/// The worktree a task's nodes work in, kept after they end so the next node of the task starts
/// there instead of the repository's main checkout.
/// Every worktree a task made or took, its node's and its subagents', and how each ended; created
/// on every open like task_relations.
const TASK_WORKTREE_RECORDS: &str = "CREATE TABLE IF NOT EXISTS task_worktree_records(\
 task_id TEXT NOT NULL REFERENCES tasks(id),\
 path TEXT NOT NULL CHECK(substr(path,1,1)='/'),\
 origin TEXT NOT NULL CHECK(origin IN('task','inherited','subagent','entered')),\
 branch TEXT,\
 discard INTEGER NOT NULL CHECK(discard IN(0,1)),\
 end TEXT CHECK(end IS NULL OR end IN('removed','kept_by_user','users_own','handed_over','released_while_idle','left_locked')),\
 PRIMARY KEY(task_id,path));";
/// What the user allowed for the rest of each open task, by the permission card it was allowed on.
const TASK_GRANTS: &str = "CREATE TABLE IF NOT EXISTS task_permission_grants(\
 task_id TEXT NOT NULL REFERENCES tasks(id),\
 card TEXT NOT NULL,\
 allows TEXT NOT NULL CHECK(json_valid(allows)),\
 uses INTEGER NOT NULL CHECK(uses>=0),\
 PRIMARY KEY(task_id,card));";
const TASK_WORKTREES: &str = "CREATE TABLE IF NOT EXISTS task_worktrees(\
 task_id TEXT PRIMARY KEY CHECK(length(task_id)>0),\
 dir TEXT NOT NULL CHECK(length(dir)>0),\
 at INTEGER NOT NULL);";

const EVENTS_VIEW: &str = "CREATE VIEW events AS SELECT revision AS seq,0 AS at,'domain' AS kind,NULL AS session,command AS body FROM command_audit;";





pub use repository::statement_counts;



/// The last state this connection loaded or committed, valid while no other
/// connection committed (`data_version`) and this one wrote nothing outside
/// the paths that refresh it (`total_changes`). Any miss falls back to a full
/// load, so a stale copy is never served.
struct Cached {
    state: Arc<DomainState>,
    data_version: i64,
    total_changes: std::cell::Cell<u64>,
}
fn task_closing_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<TaskClosing> {
    Ok(TaskClosing {
        task_id: TaskId(row.get(0)?),
        since: row.get(1)?,
        failures: row.get(2)?,
        last_error: row.get(3)?,
        next_attempt: row.get(4)?,
        attempted_cleaned_at: row.get(5)?,
        rm_started_at: row.get(6)?,
        ready_since: row.get(8)?,
        problem_id: row.get(7)?,
    })
}

fn auto_launch_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<AutoLaunch> {
    let state: String = row.get(1)?;
    let reason: Option<String> = row.get(2)?;
    Ok(AutoLaunch {
        task_id: TaskId(row.get(0)?),
        state: AutoLaunchState::parse(&state),
        reason: reason.as_deref().and_then(AutoLaunchReason::parse),
        detail: row.get(3)?,
        at: row.get(4)?,
    })
}

pub struct DomainStore {
    /// Replacing this connection requires a new DomainStore; read cursors must never be reused
    /// across a connection replacement.
    pub conn: Connection,
    read_identity: read_changes::Identity,
    live_read_trace: Option<live_read_trace::Sink>,
    before_live_read: Option<Box<dyn Fn(&str) + Send>>,
    cached: Option<Cached>,
    aggregates: alondra_store::AggregateCache,
    /// The folders no task's worktree can be: a worktree is recorded only once git lists it.
    protected: alondra_engine_ports::worktrees::WorktreeRules,
    decisions: Option<Arc<dyn wording::SdkDecisions>>,
    after_commit: Option<Box<dyn FnMut() + Send>>,
    /// The rules that apply commands, which the root hands over when it opens the store.
    rules: &'static dyn DomainRules,
}
/// The generation of the credential new executions on `account` run with: one more each time it
/// was signed in again after its sign-in expired.
pub fn audit(connection: &Connection) -> Result<()> {
    let result: String = connection.query_row("PRAGMA integrity_check", [], |row| row.get(0))?;
    ensure!(result == "ok", "database integrity check failed: {result}");
    audit_foreign_keys(connection)
}
/// `audit` for a database whose other tables a migration left as they were: only the migrated
/// tables, and the references into them, are read again. Reading every table of a database of
/// hundreds of megabytes takes most of a minute.
fn audit_tables(connection: &Connection, tables: &[String]) -> Result<()> {
    for table in tables {
        let result: String = connection.query_row("SELECT * FROM pragma_integrity_check(?1)", [table], |row| row.get(0))?;
        ensure!(result == "ok", "database integrity check of {table} failed: {result}");
    }
    let mut referencing = connection.prepare(
        "SELECT DISTINCT t.name FROM sqlite_schema t, pragma_foreign_key_list(t.name) f
         WHERE t.type='table' AND f.\"table\" IN (SELECT value FROM json_each(?1))",
    )?;
    let migrated = serde_json::to_string(tables)?;
    let mut checked: std::collections::BTreeSet<String> = tables.iter().cloned().collect();
    for name in referencing.query_map([&migrated], |row| row.get::<_, String>(0))? {
        checked.insert(name?);
    }
    for table in &checked {
        let violations: i64 = connection.query_row("SELECT count(*) FROM pragma_foreign_key_check(?1)", [table], |row| row.get(0))?;
        ensure!(violations == 0, "database foreign key check of {table} failed: {violations} violation(s)");
    }
    Ok(())
}
fn audit_foreign_keys(connection: &Connection) -> Result<()> {
    let violations: i64 = connection.query_row("SELECT count(*) FROM pragma_foreign_key_check", [], |row| row.get(0))?;
    ensure!(violations == 0, "database foreign key check failed: {violations} violation(s)");
    Ok(())
}
fn recorded_worktree_storage(conn: &Connection, path: &str) -> Result<Option<(std::path::PathBuf, alondra_engine_ports::worktrees::Repository)>> {
    for ancestor in Path::new(path).ancestors() {
        let json: Option<String> = conn.query_row("SELECT storage FROM worktree_storage WHERE path=?1", [ancestor.to_string_lossy()], |row| row.get(0)).optional()?;
        if let Some(json) = json {
            return Ok(Some((ancestor.to_path_buf(), serde_json::from_str(&json)?)));
        }
        if ancestor.join(".git").exists() { break; }
    }
    Ok(None)
}

/// How many times the process read the whole domain from disk.
static WHOLE_READS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// How many times the process has read the whole domain from disk since it started.
pub fn whole_reads() -> u64 {
    WHOLE_READS.load(std::sync::atomic::Ordering::Relaxed)
}

thread_local! {
    /// How many times this thread read the whole domain because its cached copy was stale.
    pub static FULL_LOADS: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}
fn data_version(c: &Connection) -> Result<i64> {
    Ok(c.pragma_query_value(None, "data_version", |r| r.get(0))?)
}
/// The state as of this transaction: the cached copy when it is still current,
/// otherwise a full load. Also returns whether the cache served it and the
/// `data_version` that state corresponds to, read inside the transaction so a
/// commit by another connection after ours can never be absorbed into it. What
/// the nodes reported of their MCP servers lives only in memory: a full load
/// keeps what the cached copy held.
fn state_in(cached: &Option<Cached>, tx: &Connection) -> Result<(Arc<DomainState>, bool, i64)> {
    let version = data_version(tx)?;
    let changes = tx.total_changes();
    match cached {
        Some(c) if c.data_version == version && c.total_changes.get() == changes => {
            Ok((Arc::clone(&c.state), true, version))
        }
        _ => {
            FULL_LOADS.with(|loads| loads.set(loads.get() + 1));
            WHOLE_READS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let mut state = repository::load(tx)?;
            if let Some(c) = cached {
                state.mcp = c.state.mcp.clone();
            }
            Ok((Arc::new(state), false, version))
        }
    }
}
/// The ports a store not yet protected checks worktrees with: what a test registered for the stores
/// its thread opens (`testing::wire_stores_with`), else none, so asking panics.
fn unprotected_ports() -> Arc<alondra_engine_ports::Registry> {
    let ports = Arc::new(alondra_engine_ports::Registry::default());
    #[cfg(test)]
    alondra_engine_doubles::machine::wire(&ports, alondra_daemon_support::watcher::claude_home);
    if let Some(wire) = testing::STORE_PORTS.with(std::cell::Cell::get) {
        wire(&ports);
    }
    ports
}

#[cfg(test)]
#[test]
fn a_full_disk_is_told_from_other_failures_through_the_whole_chain() {
    use alondra_engine_ports::journal::no_space;
    let full = || std::io::Error::from_raw_os_error(libc::ENOSPC);
    assert!(no_space(&anyhow::Error::from(full()).context("writing domain-capabilities.json")));
    let sqlite = rusqlite::Error::SqliteFailure(rusqlite::ffi::Error::new(rusqlite::ffi::SQLITE_FULL), None);
    assert!(no_space(&anyhow::Error::from(alondra_store::Error::Database(sqlite)).context("committing")));
    assert!(!no_space(&anyhow::anyhow!("No space left on device")), "only the error itself counts, never its text");
}

/// `now`, or when the orchestrator's batches began to fail: what its messages age against.
fn orchestrator_clock(tx: &rusqlite::Transaction<'_>, now: i64) -> rusqlite::Result<i64> {
    tx.query_row("SELECT min(?1, COALESCE((SELECT since FROM orchestrator_hold), ?1))", [now], |row| row.get(0))
}

/// Whether a message is for the orchestrator itself (not a user notification) and older than its
/// 24 hours: the outbox discards it instead of sending it, whatever its delivery says.
fn expired_for_the_orchestrator(tx: &rusqlite::Transaction<'_>, message: i64, now: i64) -> rusqlite::Result<bool> {
    tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM domain_messages m JOIN command_audit a ON a.revision=m.revision
            WHERE m.id=?1 AND m.recipient_kind='orchestrator' AND a.at<?2
            AND NOT EXISTS (SELECT 1 FROM domain_message_user_targets u WHERE u.message_id=m.id))",
        params![message, orchestrator_clock(tx, now)?.saturating_sub(ORCHESTRATOR_MESSAGE_TTL_MS)],
        |row| row.get(0),
    )
}

impl DomainStore {
    /// Begins a read transaction on this reader, ending one a holder left open. False when it
    /// could not: the reader's cursors are then void.
    pub fn begin_read(&self) -> bool {
        let mut started = true;
        if !self.conn.is_autocommit() && let Err(error) = self.conn.execute_batch("ROLLBACK") {
            log!("a domain read left open could not be ended: {error:#}");
            started = false;
        }
        if let Err(error) = self.conn.execute_batch("BEGIN DEFERRED") {
            log!("a domain read transaction could not begin: {error:#}");
            started = false;
        }
        if !started { self.read_identity.invalidate(); }
        started
    }
    pub fn end_read(&self) {
        if !self.conn.is_autocommit() && let Err(error) = self.conn.execute_batch("COMMIT") {
            log!("a domain read transaction could not end: {error:#}");
            self.read_identity.invalidate();
        }
    }
}

/// One read transaction on this store's own reader: every getter called through it reads the same
/// committed state, never part of a commit. It ends when dropped.
pub struct ReadTransaction<'a>(std::sync::MutexGuard<'a, DomainStore>, bool);

impl<'a> ReadTransaction<'a> {
    pub fn begin(store: std::sync::MutexGuard<'a, DomainStore>) -> Self {
        let started = store.begin_read();
        Self(store, started)
    }
}

impl std::ops::Deref for ReadTransaction<'_> {
    type Target = DomainStore;
    fn deref(&self) -> &DomainStore {
        &self.0
    }
}

impl std::ops::DerefMut for ReadTransaction<'_> {
    fn deref_mut(&mut self) -> &mut DomainStore {
        &mut self.0
    }
}

impl Drop for ReadTransaction<'_> {
    fn drop(&mut self) {
        self.0.end_read();
    }
}

impl DomainStore {
    pub fn on_live_read(&mut self, hook: impl Fn(&str) + Send + 'static) {
        self.before_live_read = Some(Box::new(hook));
    }
    /// Records that `task` entered `state` at `at`, after the newest revision.
    pub fn add_history_step(&mut self, task: &str, state: &str, at: i64) {
        let tx = self.conn.transaction().unwrap();
        let (epoch, revision): (String, i64) = tx.query_row(
            "SELECT data_epoch,revision FROM command_audit ORDER BY revision DESC LIMIT 1", [], |row| Ok((row.get(0)?, row.get(1)?))).unwrap();
        let (revision, command) = (revision + 1, format!("step-{}", revision + 1));
        tx.execute("INSERT INTO semantic_receipts(actor,command_id,data_epoch,digest,result) VALUES('system',?1,?2,zeroblob(32),'{}')",
            params![command, epoch]).unwrap();
        tx.execute("INSERT INTO command_audit(revision,actor,command_id,data_epoch,command,at) VALUES(?1,'system',?2,?3,'{}',?4)",
            params![revision, command, epoch, at]).unwrap();
        tx.execute("INSERT INTO task_history(revision,task_id,state,summary) VALUES(?1,?2,?3,'')", params![revision, task, state]).unwrap();
        tx.commit().unwrap();
    }
    /// Adds `tasks` finished Tasks and `steps` state changes to every Task after the newest
    /// revision: the history a long-lived domain carries.
    pub fn add_task_history(&mut self, tasks: usize, steps: usize) {
        let tx = rusqlite::Transaction::new_unchecked(&self.conn, TransactionBehavior::Deferred).unwrap();
        let request: String = tx.query_row("SELECT id FROM requests LIMIT 1", [], |row| row.get(0)).unwrap();
        let scope = alondra_store::AuthorityScope::new(epoch_of(&self.conn).unwrap()).unwrap();
        let mut journal = alondra_store::LifecycleTransaction::attach(tx, scope).unwrap();
        for task in 0..tasks {
            let id = TaskId::from(format!("finished-{task}").as_str());
            self.conn.execute("INSERT INTO tasks(id,request_id,title,state,revision,started,review_prs,archived) VALUES(?1,?2,?1,'cancelled',0,0,1,1)",
                params![id.0, request]).unwrap();
            let mut records = vec![
                LifecycleRecord::Planned { input: format!("input:{id}:history") },
                LifecycleRecord::Finished { intent: TaskEnding::Cancelling, cleanup: format!("cleanup:{id}:history"), post_merge: None },
            ];
            records.extend(owed(&replay(&id, &records).unwrap()).into_iter().map(|obligation| LifecycleRecord::Drained { obligation }));
            repository::save_journal(&mut journal, &id, &records, 0).unwrap();
        }
        journal.commit().unwrap();
        let tx = self.conn.transaction().unwrap();
        let tasks = tx.prepare("SELECT id FROM tasks").unwrap()
            .query_map([], |row| row.get::<_, String>(0)).unwrap()
            .collect::<rusqlite::Result<Vec<_>>>().unwrap();
        let (epoch, mut revision): (String, i64) = tx.query_row(
            "SELECT data_epoch,revision FROM command_audit ORDER BY revision DESC LIMIT 1", [], |row| Ok((row.get(0)?, row.get(1)?))).unwrap();
        // Far from the newest revision: the domain's next commands take the ones after it.
        revision += 1_000_000;
        for _ in 0..steps {
            for task in &tasks {
                revision += 1;
                let command = format!("history-{revision}");
                tx.execute("INSERT INTO semantic_receipts(actor,command_id,data_epoch,digest,result) VALUES('system',?1,?2,zeroblob(32),'{}')",
                    params![command, epoch]).unwrap();
                tx.execute("INSERT INTO command_audit(revision,actor,command_id,data_epoch,command,at) VALUES(?1,'system',?2,?3,'{}',?1)",
                    params![revision, command, epoch]).unwrap();
                tx.execute("INSERT INTO task_history(revision,task_id,state,summary) VALUES(?1,?2,'done','')",
                    params![revision, task]).unwrap();
            }
        }
        tx.commit().unwrap();
    }
    pub fn begin_live_read_trace(&mut self) {
        assert!(self.live_read_trace.is_none(), "live read trace already active");
        self.live_read_trace = Some(Default::default());
    }
    pub fn end_live_read_trace(&mut self) -> Vec<live_read_trace::LiveStoreRead> {
        let sink = self.live_read_trace.take().expect("live read trace not active");
        let events = sink.lock_or_recover("the live read trace").clone();
        events
    }
    fn trace_live_read(&self, getter: &'static str) -> Option<live_read_trace::Read> {
        if let Some(hook) = &self.before_live_read { hook(getter); }
        self.live_read_trace.as_ref().map(|sink| live_read_trace::Read::new(sink.clone(), getter))
    }
    /// Schedule route adapters must check the transport receipt before parsing a
    /// draft or reading current options. A retry returns the original outcome.
    pub fn transport_receipt(
        &mut self,
        (sender, request_id, digest): TransportIdentity<'_>,
    ) -> std::result::Result<Option<CommandOutcome>, StoreError> {
        let stored: Option<(Vec<u8>, String)> = self.conn.query_row(
            "SELECT digest,result FROM local_command_results WHERE sender=?1 AND request_id=?2",
            params![sender, request_id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        ).optional().map_err(anyhow::Error::from)?;
        match stored {
            Some((previous, _)) if previous != digest => Err(DomainError::new(
                "idempotency_conflict", "request ID reused with different encrypted bytes",
            ).into()),
            Some((_, result)) => Ok(Some(serde_json::from_str(&result)?)),
            None => Ok(None),
        }
    }

    pub fn open(path: &Path, rules: &'static dyn DomainRules) -> Result<Self> {
        let (conn, database) = connection::open(path)?;
        let found: i64 = conn.pragma_query_value(None, "user_version", |r| r.get(0))?;
        if found == PREVIOUS_SCHEMA_VERSION {
            lifecycle_migration::keep_copy(&conn, &database)?;
        }
        let mut tx = rusqlite::Transaction::new_unchecked(&conn, TransactionBehavior::Immediate)?;
        let version: i64 = tx.pragma_query_value(None, "user_version", |r| r.get(0))?;
        let schema_before: i64 = tx.pragma_query_value(None, "schema_version", |r| r.get(0))?;
        ensure!(version == 0 || version == SCHEMA_VERSION || version == PREVIOUS_SCHEMA_VERSION,
            "unsupported domain database schema {version}; this build requires {SCHEMA_VERSION}; database preserved at {}",
            path.display());
        ensure!(version == found, "the domain database changed while it was being opened");
        let application: i64 = tx.pragma_query_value(None, "application_id", |r| r.get(0))?;
        let tables_before = table_definitions(&tx)?;
        if version == 0 {
            let existing: i64 = tx.query_row(
                "SELECT count(*) FROM sqlite_schema WHERE name NOT LIKE 'sqlite_%'",
                [],
                |r| r.get(0),
            )?;
            ensure!(
                existing == 0 && application == 0,
                "refusing nonempty unversioned domain database"
            );
            tx.execute_batch(SCHEMA)?;
            tx.execute("INSERT INTO domain_meta(singleton,data_epoch,revision,orchestrator_generation) VALUES(1,?1,0,0)",[alondra_foundation::random_hex(32)])?;
            tx.pragma_update(None, "application_id", APPLICATION_ID)?;
            alondra_store::LifecycleTransaction::install(&mut tx)?;
        } else {
            ensure!(
                application == APPLICATION_ID,
                "not an Alondra domain database"
            );
        }
        let flagged: bool = tx.query_row("SELECT count(*) FROM pragma_table_info('agents') WHERE name='connected'", [], |r| r.get::<_, i64>(0))? == 1;
        if flagged {
            tx.execute_batch(AGENT_PHASES)?;
        }
        tx.execute_batch(TASK_MODELS)?;
        tx.execute_batch(TASK_ACCOUNTS)?;
        tx.execute_batch(provider_accounts::SCHEMA)?;
        provider_accounts::upgrade(&tx)?;
        tx.execute_batch(provider_settings::SCHEMA)?;
        tx.execute_batch(batch_effects::SCHEMA)?;
        tx.execute_batch(TASK_PROJECTS)?;
        tx.execute_batch(TASK_CONTINUATIONS)?;
        tx.execute_batch(TASK_ABSORPTIONS)?;
        tx.execute_batch(TASK_CREATIONS)?;
        tx.execute_batch(TASK_USER_INPUTS)?;
        tx.execute_batch(MERGE_VERDICTS)?;
        tx.execute_batch(PR_CHECKS)?;
        tx.execute_batch(BRANCH_REFRESHES)?;
        tx.execute_batch(NODE_LAST_WORDS)?;
        tx.execute_batch(STOPPED_NODES)?;
        tx.execute_batch(PR_BRANCHES)?;
        tx.execute_batch(MODEL_METRICS)?;
        tx.execute_batch(sdd_record::SCHEMA)?;
        tx.execute_batch(edit_notices::SCHEMA)?;
        tx.execute_batch(finished_work::USES)?;
        model_metrics::add_routing_columns(&tx)?;
        model_metrics::add_validation_columns(&tx)?;
        model_metrics::add_turn_columns(&tx)?;
        estimates::add_estimate_columns(&tx)?;
        repository::add_snooze_columns(&tx)?;
        repository::add_merge_override_column(&tx)?;
        repository::add_shortened_column(&tx)?;
        repository::add_running_reason_columns(&tx)?;
        repository::allow_update_reason(&tx)?;
        repository::add_slot_column(&tx)?;
        typed_cards::upgrade(&tx)?;
        tx.execute_batch(STOP_BLOCKS)?;
        tx.execute_batch(API_FAILURES)?;
        tx.execute_batch(ALLOWED_RULES)?;
        tx.execute_batch(TASK_WRAP_UPS)?;
        tx.execute_batch(TASK_RELATIONS)?;
        tx.execute_batch(TASK_WAITS)?;
        tx.execute_batch(DECLARED_WAITS_ARE_DEPENDENCIES)?;
        tx.execute_batch(TASK_COMMAND_RUNS)?;
        tx.execute_batch(TASK_GITHUB_WAITS)?;
        repository::add_task_pr_columns(&tx)?;
        repository::allow_several_prs_per_task(&tx)?;
        tx.execute_batch(MAINTENANCE_REQUESTS)?;
        tx.execute_batch(CLEARED_REQUESTS)?;
        tx.execute_batch(REQUEST_ORIGINS)?;
        tx.execute_batch(REQUEST_FOLDS)?;
        tx.execute_batch(REQUEST_CARD_REPLIES)?;
        let messages_known: bool = tx.query_row(
            "SELECT count(*) FROM sqlite_schema WHERE type='table' AND name='message_requests'", [], |r| r.get::<_, i64>(0),
        )? == 1;
        tx.execute_batch(MESSAGE_REQUESTS)?;
        if !messages_known {
            tx.execute_batch(MESSAGE_REQUESTS_BEFORE)?;
        }
        tx.execute_batch(ORCHESTRATOR_SESSION)?;
        tx.execute_batch(ORCHESTRATOR_BATCH)?;
        tx.execute_batch(ORCHESTRATOR_HOLD)?;
        tx.execute_batch(ORCHESTRATOR_DELIVERIES)?;
        tx.execute_batch(TASK_POST_MERGE_WORK)?;
        tx.execute_batch(TASK_POST_MERGE_TURNS)?;
        tx.execute_batch(TASK_UNCHECKED_WORKTREES)?;
        tx.execute_batch(TASK_CLEANUP_TURNS)?;
        tx.execute_batch(TASK_MERGED_ENDS)?;
        tx.execute_batch(TASK_UNDONE_POINTS)?;
        tx.execute_batch(TASK_PRIORITIES)?;
        tx.execute_batch(TASK_QUEUE_PAUSES)?;
        tx.execute_batch(TASK_SLOTS)?;
        tx.execute_batch(TASK_HOST_FAILURES)?;
        tx.execute_batch(TASK_STALLS)?;
        tx.execute_batch(TASK_OPEN_PRS)?;
        tx.execute_batch(TASK_RELEASED_NODES)?;
        tx.execute_batch(TASK_STAGES)?;
        tx.execute_batch(TASK_SPECS)?;
        tx.execute_batch(TASK_VALIDATIONS)?;
        tx.execute_batch(TASK_CHECKLISTS)?;
        tx.execute_batch(REQUEST_PLANS)?;
        tx.execute_batch(PLAN_REVIEWS)?;
        tx.execute_batch(ACCOUNTS)?;
        tx.execute_batch(MERGE_METHOD)?;
        tx.execute_batch(BRANCH_UPDATE)?;
        tx.execute_batch(DISK_ROOM)?;
        tx.execute_batch(LAUNCH_QUEUE)?;
        tx.execute_batch(TASK_CLOSINGS)?;
        tx.execute_batch(POST_MERGE_CHECKS)?;
        tx.execute_batch(TASK_LAUNCH_PLANS)?;
        tx.execute_batch(AUTO_LAUNCHES)?;
        tx.execute_batch(START_RETRIES)?;
        tx.execute_batch(LAUNCH_REFUSALS)?;
        let refusals: String = tx.query_row("SELECT sql FROM sqlite_schema WHERE type='table' AND name='launch_refusals'", [], |row| row.get(0))?;
        if !refusals.contains("'worktrees_unavailable'") {
            tx.execute_batch("ALTER TABLE launch_refusals RENAME TO launch_refusals_previous;")?;
            tx.execute_batch(LAUNCH_REFUSALS)?;
            tx.execute_batch("INSERT INTO launch_refusals SELECT * FROM launch_refusals_previous; DROP TABLE launch_refusals_previous;")?;
        }
        tx.execute_batch(INHERITED_WORKTREES)?;
        tx.execute_batch(TASK_WORKTREES)?;
        tx.execute_batch("CREATE TABLE IF NOT EXISTS worktree_storage(path TEXT PRIMARY KEY, storage TEXT NOT NULL CHECK(json_valid(storage)));")?;
        tx.execute_batch(worktree_moves::SCHEMA)?;
        tx.execute_batch(TASK_WORKTREE_RECORDS)?;
        tx.execute_batch(discarded_observations::SCHEMA)?;
        repository::allow_every_worktree_end(&tx, TASK_WORKTREE_RECORDS)?;
        tx.execute_batch(TASK_GRANTS)?;
        tx.execute_batch(SDK_HANDOVER_STEPS)?;
        tx.execute_batch(account_move::ACCOUNT_MOVE_STEPS)?;
        tx.execute_batch(provider_transition::SCHEMA)?;
        refresh_schema_object(&tx, "view", "events", EVENTS_VIEW)?;
        retention::upgrade(&tx)?;
        pr_adoption::upgrade(&tx)?;
        repository::upgrade_pr_identity(&tx)?;
        repository::drop_pr_notes_read_from_output(&tx)?;
        if version != 0 {
            refresh_schema_object(&tx, "trigger", "schedule_launch_transition", SCHEDULE_LAUNCH_TRANSITION)?;
        }
        tx.pragma_update(None, "user_version", SCHEMA_VERSION)?;
        // A process can die after terminal write and before recording its outcome.
        // Never redeliver a claim merely because the daemon restarted.
        tx.execute("UPDATE delivery_attempts SET state='uncertain',version=version+1,reason='daemon_restarted_after_claim' WHERE state='dispatching'",[])?;
        tx.execute(
            "UPDATE domain_outbox SET state='uncertain' WHERE state='dispatching'",
            [],
        )?;
        // A claimed schedule slot is consumed. Restart records uncertainty and
        // never dispatches the same run again solely because the daemon reopened.
        tx.execute("UPDATE schedule_runs SET state='interrupted',error='Alondra stopped while sending this run' WHERE state='launching'", [])?;
        tx.execute("UPDATE schedule_runs SET launch=json_set(launch,'$.state','uncertain','$.error','Alondra stopped after claiming the Claude launch') WHERE json_extract(launch,'$.state')='dispatching'", [])?;
        alondra_store::LifecycleTransaction::upgrade(&mut tx)?;
        if version == SCHEMA_VERSION { alondra_store::LifecycleTransaction::verify(&tx)?; }
        let schema_after: i64 = tx.pragma_query_value(None, "schema_version", |r| r.get(0))?;
        let migrated_tables: Option<Vec<String>> = if schema_before != schema_after {
            let tables_after = table_definitions(&tx)?;
            let changed: Vec<&String> = tables_before.iter().filter(|(name, sql)| tables_after.get(*name) != Some(sql)).map(|(name, _)| name).collect();
            (!changed.is_empty()).then(|| changed.into_iter().filter(|name| tables_after.contains_key(*name)).cloned().collect())
        } else {
            None
        };
        if version == PREVIOUS_SCHEMA_VERSION {
            lifecycle_migration::migrate(&conn, tx)
                .with_context(|| format!("the domain database at {} keeps schema {version}: moving its tasks into the lifecycle journal failed", path.display()))?;
        } else {
            tx.commit()?;
        }
        let store = Self::from_connection(conn, rules);
        if version != SCHEMA_VERSION {
            store.integrity_check()?;
        } else if let Some(tables) = migrated_tables {
            audit_tables(&store.conn, &tables)?;
        }
        store.conn.set_db_config(rusqlite::config::DbConfig::SQLITE_DBCONFIG_NO_CKPT_ON_CLOSE, false)?;
        Ok(store)
    }
    pub fn protect(&mut self, protected: alondra_engine_ports::worktrees::WorktreeRules) {
        self.protected = protected;
    }
    pub fn protected(&self) -> &alondra_engine_ports::worktrees::WorktreeRules {
        &self.protected
    }
    /// The rules this store applies commands with.
    pub fn rules(&self) -> &'static dyn DomainRules {
        self.rules
    }
    pub fn with_decisions(mut self, decisions: Arc<dyn wording::SdkDecisions>) -> Self {
        self.decisions = Some(decisions);
        self
    }
    fn from_connection(conn: Connection, rules: &'static dyn DomainRules) -> Self {
        Self {
            rules,
            conn,
            read_identity: Default::default(),
            cached: None,
            aggregates: Default::default(),
            protected: alondra_engine_ports::worktrees::WorktreeRules::new(
                alondra_engine_ports::worktrees::Protected { home: crate::options::user_home(), projects_root: crate::options::user_home().join("Projects") },
                unprotected_ports(),
            ),
            decisions: None,
            live_read_trace: None,
            before_live_read: None,
            after_commit: None,
        }
    }
    /// No schema creation, no restart recovery and no write of any kind.
    pub fn open_readonly(path: &Path, rules: &'static dyn DomainRules) -> Result<Self> {
        use std::os::unix::fs::MetadataExt;
        let parent = std::fs::canonicalize(path.parent().context("database parent required")?)?;
        let path = parent.join(path.file_name().context("database filename required")?);
        let meta = std::fs::symlink_metadata(&path)?;
        ensure!(
            meta.is_file() && meta.nlink() == 1 && meta.uid() == unsafe { libc::geteuid() },
            "unsafe domain database path"
        );
        let conn = Connection::open_with_flags(
            &path,
            rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY | rusqlite::OpenFlags::SQLITE_OPEN_NOFOLLOW,
        )?;
        conn.busy_timeout(std::time::Duration::from_secs(5))?;
        conn.pragma_update(None, "query_only", "ON")?;
        check_schema(&conn)?;
        Ok(Self::from_connection(conn, rules))
    }
    pub fn on_commit(&mut self, hook: impl FnMut() + Send + 'static) {
        self.after_commit = Some(Box::new(hook));
    }
    /// Rows this connection has written since it was opened.
    pub fn rows_written(&self) -> u64 {
        self.conn.total_changes()
    }
    fn remember(&mut self, state: Arc<DomainState>, data_version: i64) {
        self.cached = Some(Cached {
            state,
            data_version,
            total_changes: self.conn.total_changes().into(),
        });
    }
    /// Runs a write of rows that are no part of the domain: only what it changed itself is left out
    /// of what makes the cached state stale, so a change of the domain nobody cached still does.
    fn beside_the_domain<T>(&self, write: impl FnOnce(&Connection) -> T) -> T {
        let before = self.conn.total_changes();
        let written = write(&self.conn);
        self.leave_out_changes_since(before);
        written
    }
    /// Leaves out what this connection wrote since it had made `before` changes: rows beside the
    /// domain, or a transaction undone, whose writes SQLite still counts.
    fn leave_out_changes_since(&self, before: u64) {
        if let Some(cached) = &self.cached {
            cached.total_changes.set(cached.total_changes.get() + (self.conn.total_changes() - before));
        }
    }
    /// The domain's own tables changed and no command says how: the next use reads them again,
    /// whatever is written beside the domain before it.
    fn changed_outside_a_command(&mut self) {
        self.cached = None;
    }
    /// Delivery and receipt rows are not domain state; writing them keeps the cache.
    fn note_side_write(&mut self) {
        if let Some(cached) = &self.cached {
            cached.total_changes.set(self.conn.total_changes());
        }
    }
    /// The domain as its tables hold it now, read afresh into a copy nobody else shares: what
    /// takes it apart to see what each of its parts weighs.
    pub fn load_owned(&mut self) -> Result<DomainState> {
        let tx = self.conn.transaction()?;
        check_schema(&tx)?;
        repository::load(&tx)
    }
    pub fn load(&mut self) -> Result<Arc<DomainState>> {
        let tx = self.conn.transaction()?;
        check_schema(&tx)?;
        let (state, hit, version) = state_in(&self.cached, &tx)?;
        tx.commit()?;
        if !hit {
            self.remember(Arc::clone(&state), version);
        }
        Ok(state)
    }
    pub fn schedule_request_tools(&mut self, request_id: &RequestId) -> Result<Option<Vec<String>>> {
        let tx = self.conn.transaction()?;
        check_schema(&tx)?;
        let patterns = repository::load_schedule_request_tools(&tx, request_id)?;
        tx.commit()?;
        Ok(patterns)
    }
    pub fn was_schedule_launch_failed(&self, request_id: &RequestId) -> Result<bool> {
        check_schema(&self.conn)?;
        repository::was_schedule_launch_failed(&self.conn, request_id)
    }
    pub fn integrity_check(&self) -> Result<()> {
        audit(&self.conn)
    }
    pub fn execute_authenticated(
        &mut self,
        actor: &Actor,
        envelope: &CommandEnvelope,
        transport: Option<TransportIdentity<'_>>,
    ) -> std::result::Result<Commit, StoreError> {
        self.execute_envelope(actor, envelope, transport, false, Attached::None)
    }
    /// A new request or card reply with its launch choices in the same transaction.
    pub fn execute_launching(
        &mut self,
        actor: &Actor,
        envelope: &CommandEnvelope,
        transport: Option<TransportIdentity<'_>>,
        launch: &RequestLaunch,
    ) -> std::result::Result<Commit, StoreError> {
        if !matches!(envelope.command, Command::CreateRequest { .. } | Command::CreateCardReply { .. } | Command::TellNode { from_user: true, .. }) {
            return Err(DomainError::new("invalid_input", "only a new Request has a launch").into());
        }
        self.execute_envelope(actor, envelope, transport, true, Attached::Request(launch))
    }
    /// The project and effort each Request was asked for with, by Request.
    pub fn request_launch_summaries(&self) -> Result<std::collections::BTreeMap<RequestId, (Option<String>, Option<String>)>> {
        let mut trace = self.trace_live_read("request_launch_summaries");
        let mut query = self.conn.prepare("SELECT request_id,project,json_extract(options,'$.effort') FROM request_launch")?;
        if let Some(trace) = &mut trace { trace.statement(); }
        let rows = query.query_map([], |row| { if let Some(trace) = &mut trace { trace.row(); } Ok((RequestId(row.get(0)?), (row.get(1)?, row.get(2)?))) })?;
        let values = rows.collect::<rusqlite::Result<_>>()?;
        if let Some(trace) = &mut trace { trace.complete(); }
        Ok(values)
    }
    pub fn request_launch(&mut self, request_id: &RequestId) -> Result<Option<RequestLaunch>> {
        let tx = self.conn.transaction_with_behavior(TransactionBehavior::Deferred)?;
        let launch = repository::load_request_launch(&tx, request_id)?;
        tx.commit()?;
        Ok(launch)
    }
    /// Producers have no protocol read for the cursor: an expected_revision of
    /// zero is filled with the current revision under the writer lock, while
    /// the semantic receipt still keys on the bytes the producer sent.
    pub fn execute_filling_revision(
        &mut self,
        actor: &Actor,
        envelope: &CommandEnvelope,
    ) -> std::result::Result<Commit, StoreError> {
        self.execute_envelope(actor, envelope, None, true, Attached::None)
    }
    /// A `CreateTask` that also stores how Alondra starts the Task, in the same transaction.
    fn execute_envelope(
        &mut self,
        actor: &Actor,
        envelope: &CommandEnvelope,
        transport: Option<TransportIdentity<'_>>,
        fill_revision: bool,
        attached: Attached<'_>,
    ) -> std::result::Result<Commit, StoreError> {
        let before = self.conn.total_changes();
        let staged = self.stage_envelope(actor, envelope, transport, fill_revision, attached);
        match &staged {
            Ok(staged) if staged.remember => self.remember(Arc::clone(&staged.commit.state), staged.version),
            _ => self.leave_out_changes_since(before),
        }
        staged.map(|staged| staged.commit)
    }
    fn stage_envelope(
        &mut self,
        actor: &Actor,
        envelope: &CommandEnvelope,
        transport: Option<TransportIdentity<'_>>,
        fill_revision: bool,
        attached: Attached<'_>,
    ) -> std::result::Result<command::PreparedCommit, StoreError> {
        let tx = rusqlite::Transaction::new_unchecked(&self.conn, TransactionBehavior::Immediate).map_err(anyhow::Error::from)?;
        let scope = alondra_store::AuthorityScope::new(epoch_of(&self.conn)?)?;
        let mut journal = alondra_store::LifecycleTransaction::attach_cached(tx, scope, &self.aggregates)?;
        let (conn, cached, protected, rules) = (&self.conn, &self.cached, &self.protected, self.rules);
        let staged = journal.inspect_mut(|journal| {
            command::stage(conn, command::Base::Stored(cached), protected, rules, actor, envelope, transport, fill_revision, attached, journal)
        })?;
        let mut staged = staged;
        staged.commit.sealed = Some(journal.commit()?);
        if !staged.commit.replayed && let Some(hook) = &mut self.after_commit {
            hook();
        }
        Ok(staged)
    }
}
/// What a Task's history says about the step, when the command that moved it carried words.
fn history_summary(command: &Command) -> String {
    let words = match command {
        Command::PresentResult { body, .. } | Command::AskQuestion { body, .. } | Command::RequestAction { body, .. } => body,
        _ => return String::new(),
    };
    words.lines().map(str::trim).find(|line| !line.is_empty()).unwrap_or_default().chars().take(200).collect()
}

fn epoch_of(conn: &Connection) -> Result<alondra_foundation::DataEpoch> {
    let epoch: String = conn.query_row("SELECT data_epoch FROM domain_meta WHERE singleton=1", [], |r| r.get(0))?;
    Ok(alondra_foundation::DataEpoch(epoch))
}
enum Claimed {
    Absent,
    Discarded,
    Claimed(DeliveryClaim),
}
impl Claimed {
    fn changed(&self) -> bool {
        !matches!(self, Self::Absent)
    }
    fn claim(self) -> Option<DeliveryClaim> {
        match self {
            Self::Claimed(claim) => Some(claim),
            Self::Absent | Self::Discarded => None,
        }
    }
}
fn claim_in(tx: &rusqlite::Transaction<'_>, id: i64, expire_orchestrator: bool, test_now: Option<i64>) -> Result<Claimed> {
    let row = tx.query_row(
        "SELECT m.id,CASE WHEN u.message_id IS NOT NULL THEN 'user' ELSE m.recipient_kind END,
            m.agent_id,m.task_id,m.interaction_id,m.message,o.state,a.at,m.recipient_kind,
            u.message_id IS NOT NULL
         FROM domain_messages m JOIN command_audit a ON a.revision=m.revision
         JOIN domain_outbox o ON o.message_id=m.id
         LEFT JOIN domain_message_user_targets u ON u.message_id=m.id
         WHERE m.id=?1 AND o.state IN('pending','retryable')",
        [id],
        |r| Ok((OutboxMessage {
            id: r.get(0)?, recipient_kind: r.get(1)?, agent_id: r.get(2)?,
            task_id: r.get(3)?, interaction_id: r.get(4)?, message: r.get(5)?, state: r.get(6)?,
        }, r.get::<_, i64>(7)?, r.get::<_, String>(8)?, r.get::<_, bool>(9)?)),
    ).optional()?;
    let Some((message, created_at, actual_recipient, user_target)) = row else {
        return Ok(Claimed::Absent);
    };
    if expire_orchestrator && actual_recipient == "orchestrator" && !user_target {
        let now = test_now.unwrap_or_else(alondra_core::now_millis);
        if created_at < orchestrator_clock(tx, now)?.saturating_sub(ORCHESTRATOR_MESSAGE_TTL_MS) {
            tx.execute(
                "UPDATE domain_outbox SET state='discarded' WHERE message_id=?1 AND state IN('pending','retryable')",
                [id],
            )?;
            return Ok(Claimed::Discarded);
        }
    }
    tx.execute("INSERT INTO delivery_attempts(message_id,state,version,reason) VALUES(?1,'dispatching',1,NULL)",[id])?;
    let attempt_id = tx.last_insert_rowid();
    tx.execute(
        "UPDATE domain_outbox SET state='dispatching' WHERE message_id=?1",
        [id],
    )?;
    Ok(Claimed::Claimed(DeliveryClaim {
        attempt_id,
        version: 1,
        message,
    }))
}
fn table_definitions(conn: &Connection) -> rusqlite::Result<std::collections::BTreeMap<String, String>> {
    let mut statement = conn.prepare(
        "SELECT name,sql FROM sqlite_schema WHERE type='table' AND name NOT GLOB 'sqlite_*' AND sql IS NOT NULL",
    )?;
    let rows = statement.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?;
    rows.collect()
}

fn refresh_schema_object(conn: &Connection, kind: &str, name: &str, definition: &str) -> Result<()> {
    let installed: Option<String> = conn.query_row(
        "SELECT sql FROM sqlite_schema WHERE type=?1 AND name=?2", [kind, name], |r| r.get(0),
    ).optional()?;
    fn sql(text: &str) -> &str { text.trim().trim_end_matches(';') }
    if installed.as_deref().map(sql) != Some(sql(definition)) {
        conn.execute_batch(&format!("DROP {kind} IF EXISTS {name}; {definition}"))?;
    }
    Ok(())
}
fn check_schema(conn: &Connection) -> Result<()> {
    ensure!(
        conn.pragma_query_value(None, "user_version", |r| r.get::<_, i64>(0))? == SCHEMA_VERSION
            && conn.pragma_query_value(None, "application_id", |r| r.get::<_, i64>(0))?
                == APPLICATION_ID,
        "domain schema changed while daemon was running"
    );
    Ok(())
}
fn ensure_no_effects(outcome: &CommandOutcome) -> Result<()> {
    ensure!(
        outcome.effects.is_empty(),
        "unchanged command produced effects"
    );
    Ok(())
}

pub use alondra_engine_ports::outbox::OutboxMessage;

/// The host the domain names an orchestrator batch's SDK run by: never a task's.
use alondra_engine_ports::journal::BATCH_HOST;
use alondra_engine_ports::journal::TaskStepTime;









impl DomainStore {
    /// Rows this connection has written, commits and side tables alike, and the newest committed
    /// revision: whatever is read from the store stays the same while both do.
    pub fn write_mark(&self) -> Result<(u64, Revision)> {
        let newest: i64 = self.conn.query_row("SELECT coalesce(max(revision),0) FROM command_audit", [], |row| row.get(0))?;
        Ok((self.conn.total_changes(), newest as Revision))
    }
    /// What a reader connection sees committed: a number that changes with every commit of
    /// another connection, commands and side tables alike, and the newest committed revision.
    pub fn read_mark(&self) -> Result<(u64, Revision)> {
        let newest: i64 = self.conn.query_row("SELECT coalesce(max(revision),0) FROM command_audit", [], |row| row.get(0))?;
        Ok((data_version(&self.conn)? as u64, newest as Revision))
    }
    /// The steps of every Task after the commit `after`, oldest first. History only grows, so who
    /// kept what the earlier ones said needs no other.
    pub fn task_steps_since(&self, after: Revision) -> Result<Vec<TaskStepTime>> {
        let mut trace = self.trace_live_read("task_steps_since");
        let mut query = self.conn.prepare("SELECT h.revision,h.task_id,h.state='running',a.at FROM task_history h
            JOIN command_audit a ON a.revision=h.revision WHERE h.revision>?1 ORDER BY h.revision")?;
        if let Some(trace) = &mut trace { trace.statement(); }
        let rows = query.query_map([i64::try_from(after)?], |row| {
            if let Some(trace) = &mut trace { trace.row(); }
            Ok(TaskStepTime { revision: row.get::<_, i64>(0)? as Revision, task: TaskId(row.get(1)?), running: row.get(2)?, at: row.get(3)? })
        })?;
        let values = rows.collect::<rusqlite::Result<_>>()?;
        if let Some(trace) = &mut trace {
            trace.vm_steps(query.get_status(rusqlite::StatementStatus::VmStep));
            trace.complete();
        }
        Ok(values)
    }
    /// When each Task last entered its state.
    pub fn task_state_times(&self) -> Result<std::collections::BTreeMap<TaskId, i64>> {
        let mut trace = self.trace_live_read("task_state_times");
        // task_history's key starts with revision, so a per-task max(revision) subquery scans
        // the whole history once per row; one grouped pass stays linear.
        let mut query = self.conn.prepare("SELECT h.task_id,a.at FROM (SELECT task_id,max(revision) AS revision FROM task_history GROUP BY task_id) h
            JOIN command_audit a ON a.revision=h.revision")?;
        if let Some(trace) = &mut trace { trace.statement(); }
        let rows = query.query_map([], |row| { if let Some(trace) = &mut trace { trace.row(); } Ok((TaskId(row.get(0)?), row.get(1)?)) })?;
        let values = rows.collect::<rusqlite::Result<_>>()?;
        if let Some(trace) = &mut trace {
            trace.vm_steps(query.get_status(rusqlite::StatementStatus::VmStep));
            trace.complete();
        }
        Ok(values)
    }
    pub fn request_times(&self) -> Result<std::collections::BTreeMap<RequestId, i64>> {
        let mut trace = self.trace_live_read("request_times");
        let mut query = self.conn.prepare("SELECT id,created_at FROM requests")?;
        if let Some(trace) = &mut trace { trace.statement(); }
        let rows = query.query_map([], |row| { if let Some(trace) = &mut trace { trace.row(); } Ok((RequestId(row.get(0)?), row.get(1)?)) })?;
        let values = rows.collect::<rusqlite::Result<_>>()?;
        if let Some(trace) = &mut trace { trace.complete(); }
        Ok(values)
    }
    /// When the commits of these revisions were made.
    pub fn revision_times(&self, revisions: &[Revision]) -> Result<std::collections::BTreeMap<Revision, i64>> {
        let mut trace = self.trace_live_read("revision_times");
        let mut times = std::collections::BTreeMap::new();
        if revisions.is_empty() {
            self.conn.prepare("SELECT at FROM command_audit WHERE revision=?1")?;
        }
        for revisions in revisions.chunks(512) {
            let marks = vec!["?"; revisions.len()].join(",");
            let mut query = self.conn.prepare(&format!(
                "SELECT revision,at FROM command_audit WHERE revision IN ({marks})"
            ))?;
            if let Some(trace) = &mut trace { trace.statement(); }
            let rows = query.query_map(
                rusqlite::params_from_iter(revisions.iter().map(|revision| *revision as i64)),
                |row| {
                    if let Some(trace) = &mut trace { trace.row(); }
                    Ok((row.get::<_, i64>(0)? as Revision, row.get::<_, i64>(1)?))
                },
            )?;
            for row in rows {
                let (revision, at) = row?;
                times.insert(revision, at);
            }
        }
        if let Some(trace) = &mut trace { trace.complete(); }
        Ok(times)
    }
    pub fn api_failures(&self) -> Result<std::collections::BTreeMap<AgentId, alondra_daemon_engine_model::Streak>> {
        let mut statement = self.conn.prepare("SELECT agent_id,failures,first_at,last_at,card FROM api_failures")?;
        let rows = statement.query_map([], |row| Ok((AgentId(row.get(0)?), alondra_daemon_engine_model::Streak {
            failures: row.get(1)?, first_at: row.get(2)?, last_at: row.get(3)?, card: row.get::<_, Option<String>>(4)?.map(InteractionId),
        })))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }
    pub fn set_api_failures(&self, agent: &AgentId, streak: Option<&alondra_daemon_engine_model::Streak>) -> Result<()> {
        self.beside_the_domain(|conn| match streak {
            None => conn.execute("DELETE FROM api_failures WHERE agent_id=?1", [&agent.0]),
            Some(streak) => conn.execute(
                "INSERT INTO api_failures(agent_id,failures,first_at,last_at,card) VALUES(?1,?2,?3,?4,?5) ON CONFLICT(agent_id) DO UPDATE SET failures=excluded.failures,first_at=excluded.first_at,last_at=excluded.last_at,card=excluded.card",
                params![agent.0, streak.failures, streak.first_at, streak.last_at, streak.card.as_ref().map(|card| card.0.as_str())]),
        })?;
        Ok(())
    }
    pub fn record_allowed_rule(&self, rule: &alondra_daemon_engine_model::AllowedRule) -> Result<()> {
        self.beside_the_domain(|conn| conn.execute(
            "INSERT INTO allowed_rules(repo,settings,rule,added_at,task_id,interaction_id,machine,state) VALUES(?1,?2,?3,?4,?5,?6,?7,?8) ON CONFLICT(settings,rule) DO UPDATE SET repo=excluded.repo,added_at=excluded.added_at,task_id=excluded.task_id,interaction_id=excluded.interaction_id,machine=excluded.machine,state=excluded.state",
            params![rule.repo, rule.settings, rule.rule, rule.added_at, rule.task_id, rule.interaction_id, rule.machine, rule.state.as_str()]))?;
        Ok(())
    }
    pub fn allowed_rules(&self) -> Result<Vec<alondra_daemon_engine_model::AllowedRule>> {
        let mut statement = self.conn.prepare("SELECT id,repo,settings,rule,added_at,task_id,interaction_id,machine,state FROM allowed_rules ORDER BY repo,rule")?;
        let rows = statement.query_map([], |row| Ok(alondra_daemon_engine_model::AllowedRule {
            id: row.get(0)?, repo: row.get(1)?, settings: row.get(2)?, rule: row.get(3)?, added_at: row.get(4)?, task_id: row.get(5)?,
            interaction_id: row.get(6)?, machine: row.get(7)?,
            state: alondra_daemon_engine_model::RuleState::parse(&row.get::<_, String>(8)?),
        }))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }
    pub fn set_allowed_rule_state(&self, id: i64, state: alondra_daemon_engine_model::RuleState) -> Result<()> {
        self.beside_the_domain(|conn| conn.execute("UPDATE allowed_rules SET state=?2 WHERE id=?1", params![id, state.as_str()]))?;
        Ok(())
    }
    /// Gives each task saved before tasks kept their project the one it can still be told from:
    /// the project its request or its schedule asked for, else the folder under the projects root
    /// its launch plan or one of its worktrees is in. A task none of them names keeps none.
    pub fn fill_task_projects(&mut self, root: &Path) -> Result<usize> {
        let tx = self.conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let found = {
            let mut query = tx.prepare(
                "SELECT t.id, launch.project, json_extract(run.definition_snapshot,'$.project'), json_extract(plan.plan,'$.cwd'),
                  (SELECT min(path) FROM task_worktree_records worktree WHERE worktree.task_id=t.id)
                 FROM tasks t
                 LEFT JOIN request_launch launch ON launch.request_id=t.request_id
                 LEFT JOIN schedule_runs run ON run.task_id=t.id
                 LEFT JOIN task_launch_plans plan ON plan.task_id=t.id
                 WHERE NOT EXISTS(SELECT 1 FROM task_projects p WHERE p.task_id=t.id)",
            )?;
            let rows = query.query_map([], |row| {
                let folder = |at: usize| row.get::<_, Option<String>>(at).map(|path| path.and_then(|path| alondra_core::options::project_of(root, Path::new(&path))));
                let project = row.get::<_, Option<String>>(1)?.or(row.get(2)?).or(folder(3)?).or(folder(4)?);
                Ok((row.get::<_, String>(0)?, project))
            })?;
            rows.filter_map(|row| row.map(|(task, project)| project.map(|project| (task, project))).transpose())
                .collect::<rusqlite::Result<Vec<_>>>()?
        };
        for (task, project) in &found {
            tx.execute("INSERT INTO task_projects(task_id,project) VALUES(?1,?2)", params![task, project])?;
        }
        tx.commit()?;
        if !found.is_empty() { self.changed_outside_a_command(); }
        Ok(found.len())
    }
    /// Gives each task saved without its model the one it can still be told from: the model its
    /// last launch chose, else, once it ended, the one its sessions spent most on. A running task
    /// launched on the provider's default keeps none, so a relaunch still leaves the default.
    pub fn fill_task_models(&mut self) -> Result<usize> {
        let tx = self.conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let filled = tx.execute(
            "INSERT INTO task_models(task_id,model,chosen_by)
             SELECT id,model,chosen_by FROM (SELECT t.id,
               coalesce((SELECT d.model FROM model_decisions d WHERE d.task_id=t.id AND d.kind IN('launch','relaunch') AND d.model IS NOT NULL ORDER BY d.at DESC,d.id DESC LIMIT 1),
                 CASE WHEN t.state IN('done','cancelled') THEN coalesce(
                   (SELECT u.model FROM task_model_usage u WHERE u.task_id=t.id ORDER BY u.cost_micros DESC,u.output DESC LIMIT 1),
                   (SELECT u.model FROM usage_sessions u WHERE u.task_id=t.id GROUP BY u.model ORDER BY sum(u.cost_micros) DESC,sum(u.output) DESC LIMIT 1)) END) AS model,
               coalesce((SELECT d.chosen_by FROM model_decisions d WHERE d.task_id=t.id AND d.kind IN('launch','relaunch') ORDER BY d.at DESC,d.id DESC LIMIT 1),'orchestrator') AS chosen_by
              FROM tasks t WHERE NOT EXISTS(SELECT 1 FROM task_models m WHERE m.task_id=t.id))
             WHERE model IS NOT NULL AND length(model)>0",
            [],
        )?;
        tx.commit()?;
        if filled > 0 { self.changed_outside_a_command(); }
        Ok(filled)
    }
    pub fn launch_plan(&self, task_id: &TaskId) -> Result<Option<alondra_daemon_engine_model::LaunchPlan>> {
        let plan: Option<String> = self.conn.query_row("SELECT plan FROM task_launch_plans WHERE task_id=?1", [&task_id.0], |row| row.get(0)).optional()?;
        plan.map(|plan| serde_json::from_str(&plan).context("stored launch plan")).transpose()
    }
    pub fn set_launch_plan(&mut self, task_id: &TaskId, plan: &alondra_daemon_engine_model::LaunchPlan, now: i64) -> Result<()> {
        self.conn.execute(
            "INSERT INTO task_launch_plans(task_id,plan,role,at) VALUES(?1,?2,?3,?4) ON CONFLICT(task_id) DO UPDATE SET plan=excluded.plan,role=excluded.role,at=excluded.at",
            params![task_id.0, serde_json::to_string(plan)?, plan.role.map(|role| role.as_str()), now])?;
        self.note_side_write();
        Ok(())
    }
    /// Updates the queued fields in the same transaction as the stored plan, preserving queue context.
    pub fn change_launch_plan(&mut self, task_id: &TaskId, plan: &alondra_daemon_engine_model::LaunchPlan,
        changes: Option<&serde_json::Value>, now: i64) -> Result<()> {
        let tx = self.conn.transaction()?;
        tx.execute(
            "INSERT INTO task_launch_plans(task_id,plan,role,at) VALUES(?1,?2,?3,?4) ON CONFLICT(task_id) DO UPDATE SET plan=excluded.plan,role=excluded.role",
            params![task_id.0, serde_json::to_string(plan)?, plan.role.map(|role| role.as_str()), now])?;
        let queued: Option<String> = tx.query_row("SELECT body FROM launch_queue WHERE task_id=?1", [&task_id.0], |row| row.get(0)).optional()?;
        if let Some(queued) = queued {
            let mut body: serde_json::Value = serde_json::from_str(&queued)?;
            if let Some(changes) = changes {
                let fields = body["body"].as_object_mut().ok_or_else(|| anyhow::anyhow!("invalid queued launch body"))?;
                fields.extend(changes.as_object().unwrap().clone());
                if changes.get("model").is_some() {
                    fields.remove("provider");
                }
            } else {
                body = alondra_daemon_engine_model::LaunchBody::from_plan(task_id.clone(), plan).to_queue();
            }
            tx.execute("UPDATE launch_queue SET body=?2 WHERE task_id=?1", params![task_id.0, serde_json::to_string(&body)?])?;
        }
        tx.commit()?;
        self.note_side_write();
        Ok(())
    }
    pub fn inherited_worktree(&self, agent_id: &str) -> Result<Option<String>> {
        Ok(self.conn.query_row("SELECT dir FROM inherited_worktrees WHERE agent_id=?1", [agent_id], |row| row.get(0)).optional()?)
    }
    pub fn set_inherited_worktree(&mut self, agent_id: &str, dir: &str, from_agent: &str, now: i64) -> Result<()> {
        self.conn.execute(
            "INSERT INTO inherited_worktrees(agent_id,dir,from_agent,at) VALUES(?1,?2,?3,?4) ON CONFLICT(agent_id) DO UPDATE SET dir=excluded.dir,from_agent=excluded.from_agent,at=excluded.at",
            params![agent_id, dir, from_agent, now])?;
        self.note_side_write();
        Ok(())
    }
    pub fn task_worktree(&self, task_id: &TaskId) -> Result<Option<String>> {
        Ok(self.conn.query_row("SELECT dir FROM task_worktrees WHERE task_id=?1", [&task_id.0], |row| row.get(0)).optional()?)
    }
    pub fn unchecked_worktrees(&self, task_id: &TaskId) -> Result<Vec<alondra_engine_ports::worktrees::Unchecked>> {
        let mut query = self.conn.prepare("SELECT path,origin,branch FROM task_unchecked_worktrees WHERE task_id=?1 ORDER BY path")?;
        let rows = query.query_map([&task_id.0], |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?, row.get(2)?)))?;
        rows.map(|row| {
            let (path, origin, branch) = row?;
            Ok(alondra_engine_ports::worktrees::Unchecked { path, origin: serde_json::from_str(&origin)?, branch })
        }).collect()
    }
    pub fn forget_unchecked_worktree(&mut self, task_id: &TaskId, path: &str) -> Result<()> {
        self.conn.execute("DELETE FROM task_unchecked_worktrees WHERE task_id=?1 AND path=?2", params![task_id.0, path])?;
        self.note_side_write();
        Ok(())
    }
    pub fn pr_branches(&self) -> Result<std::collections::BTreeMap<alondra_domain_model::PrId, String>> {
        let mut query = self.conn.prepare("SELECT pr_id,branch FROM pr_branches")?;
        let rows = query.query_map([], |row| Ok((alondra_domain_model::PrId(row.get(0)?), row.get(1)?)))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }
    pub fn record_pr_branch(&mut self, pr: &alondra_domain_model::PrId, branch: &str) -> Result<()> {
        self.beside_the_domain(|conn| conn.execute("INSERT INTO pr_branches(pr_id,branch) VALUES(?1,?2) ON CONFLICT(pr_id) DO UPDATE SET branch=excluded.branch WHERE branch<>excluded.branch",
            params![pr.0, branch]))?;
        Ok(())
    }
    pub fn task_worktrees(&self) -> Result<Vec<(TaskId, String)>> {
        let mut query = self.conn.prepare("SELECT task_id,dir FROM task_worktrees ORDER BY task_id")?;
        let rows = query.query_map([], |row| Ok((TaskId(row.get(0)?), row.get(1)?)))?;
        let rows = rows.collect::<rusqlite::Result<Vec<(TaskId, String)>>>()?;
        rows.into_iter().map(|(task, path)| {
            let owned: Option<String> = self.conn.query_row(
                "SELECT r.path FROM task_worktree_records r JOIN worktree_storage s ON s.path=r.path \
                 WHERE r.task_id=?1 AND r.origin IN('task','inherited') AND r.end IS NULL \
                 AND (?2=r.path OR substr(?2,1,length(r.path)+1)=r.path||'/') ORDER BY length(r.path) DESC LIMIT 1",
                params![task.0, path], |row| row.get(0)).optional()?;
            Ok((task, owned.unwrap_or(path)))
        }).collect()
    }
    pub fn worktree_storage(&self, path: &str) -> Result<Option<alondra_engine_ports::worktrees::Repository>> {
        Ok(self.worktree_storage_at(path)?.map(|(_, record)| record))
    }
    pub fn worktree_storage_at(&self, path: &str) -> Result<Option<(std::path::PathBuf, alondra_engine_ports::worktrees::Repository)>> {
        recorded_worktree_storage(&self.conn, path)
    }
    pub fn set_task_worktree(&mut self, task_id: &TaskId, dir: &str, now: i64) -> Result<()> {
        if let Some(storage) = self.protected.stored(Path::new(dir)) {
            self.conn.execute("INSERT INTO worktree_storage(path,storage) VALUES(?1,?2) ON CONFLICT(path) DO UPDATE SET storage=excluded.storage",
                params![dir, serde_json::to_string(&storage)?])?;
        }
        self.conn.execute(
            "INSERT INTO task_worktrees(task_id,dir,at) VALUES(?1,?2,?3) ON CONFLICT(task_id) DO UPDATE SET dir=excluded.dir,at=excluded.at",
            params![task_id.0, dir, now])?;
        self.note_side_write();
        Ok(())
    }
    /// Attachments whose content still sits where a node put it, outside Alondra's files folder:
    /// (interaction, attachment id, name, digest, reference).
    pub fn attachments_kept_elsewhere(&self) -> Result<Vec<(String, String, String, String, String)>> {
        let mut query = self.conn.prepare(
            "SELECT interaction_id,id,name,content_digest,content_reference FROM interaction_attachments WHERE content_reference NOT LIKE 'files/%'")?;
        let rows = query.query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?, row.get(4)?)))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }
    /// Points an attachment at Alondra's own copy of its content.
    pub fn keep_attachment_at(&mut self, interaction: &str, id: &str, reference: &str) -> Result<()> {
        self.conn.execute(
            "UPDATE interaction_attachments SET content_reference=?3 WHERE interaction_id=?1 AND id=?2",
            params![interaction, id, reference])?;
        self.changed_outside_a_command();
        Ok(())
    }
    pub fn forget_inherited_worktree(&mut self, agent_id: &str) -> Result<()> {
        if self.conn.execute("DELETE FROM inherited_worktrees WHERE agent_id=?1", [agent_id])? > 0 {
            self.note_side_write();
        }
        Ok(())
    }
    /// When each task with a launch plan got it.
    pub fn planned_tasks(&self) -> Result<std::collections::BTreeMap<TaskId, i64>> {
        let mut query = self.conn.prepare("SELECT task_id,at FROM task_launch_plans")?;
        let rows = query.query_map([], |row| Ok((TaskId(row.get(0)?), row.get(1)?)))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }
    /// Every task a launch plan names a role for.
    pub fn task_roles(&self) -> Result<std::collections::BTreeMap<TaskId, String>> {
        let mut query = self.conn.prepare("SELECT task_id,role FROM task_launch_plans WHERE role IS NOT NULL")?;
        let rows = query.query_map([], |row| Ok((TaskId(row.get(0)?), row.get(1)?)))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }
    pub fn auto_launch(&self, task_id: &TaskId) -> Result<Option<AutoLaunch>> {
        Ok(self.conn.query_row("SELECT task_id,state,reason,detail,at FROM auto_launches WHERE task_id=?1", [&task_id.0], auto_launch_from_row).optional()?)
    }
    pub fn auto_launches(&self) -> Result<Vec<AutoLaunch>> {
        let mut query = self.conn.prepare("SELECT task_id,state,reason,detail,at FROM auto_launches ORDER BY task_id")?;
        Ok(query.query_map([], auto_launch_from_row)?.collect::<rusqlite::Result<_>>()?)
    }
    /// Takes the one automatic launch of a task: false when it was taken before. A blocked row is
    /// taken again only with `retry`.
    pub fn claim_auto_launch(&mut self, task_id: &TaskId, now: i64, retry: bool) -> Result<bool> {
        let inserted = self.conn.execute(
            "INSERT INTO auto_launches(task_id,state,at) VALUES(?1,'launching',?2) ON CONFLICT(task_id) DO NOTHING",
            params![task_id.0, now])?;
        let claimed = inserted == 1 || (retry && self.conn.execute(
            "UPDATE auto_launches SET state='launching',reason=NULL,detail=NULL,at=?2 WHERE task_id=?1 AND state='blocked'",
            params![task_id.0, now])? == 1);
        self.note_side_write();
        Ok(claimed)
    }
    pub fn set_auto_launch(&mut self, task_id: &TaskId, state: AutoLaunchState, reason: Option<AutoLaunchReason>, detail: Option<&str>, now: i64) -> Result<()> {
        self.conn.execute(
            "INSERT INTO auto_launches(task_id,state,reason,detail,at) VALUES(?1,?2,?3,?4,?5) ON CONFLICT(task_id) DO UPDATE SET state=excluded.state,reason=excluded.reason,detail=excluded.detail,at=excluded.at",
            params![task_id.0, state.as_str(), reason.map(AutoLaunchReason::as_str), detail, now])?;
        self.note_side_write();
        Ok(())
    }
    pub fn launch_refusals(&self) -> Result<Vec<(TaskId, String, Option<String>)>> {
        let mut trace = self.trace_live_read("launch_refusals");
        let mut query = self.conn.prepare("SELECT task_id,reason,detail FROM launch_refusals ORDER BY task_id")?;
        if let Some(trace) = &mut trace { trace.statement(); }
        let rows = query.query_map([], |row| { if let Some(trace) = &mut trace { trace.row(); } Ok((TaskId(row.get(0)?), row.get(1)?, row.get(2)?)) })?;
        let values = rows.collect::<rusqlite::Result<_>>()?;
        if let Some(trace) = &mut trace { trace.complete(); }
        Ok(values)
    }
    pub fn set_launch_refusal(&mut self, task_id: &TaskId, refusal: Option<(&str, Option<&str>)>, now: i64) -> Result<()> {
        match refusal {
            Some((reason, detail)) => self.conn.execute(
                "INSERT INTO launch_refusals(task_id,reason,detail,at) VALUES(?1,?2,?3,?4) ON CONFLICT(task_id) DO UPDATE SET reason=excluded.reason,detail=excluded.detail,at=excluded.at",
                params![task_id.0, reason, detail, now])?,
            None => self.conn.execute("DELETE FROM launch_refusals WHERE task_id=?1", [&task_id.0])?,
        };
        self.note_side_write();
        Ok(())
    }

    pub fn launch_queue(&self) -> Result<Vec<QueuedLaunch>> {
        let mut query = self.conn.prepare("SELECT task_id,body,origin,enqueued_at FROM launch_queue ORDER BY enqueued_at,task_id")?;
        let rows = query.query_map([], |row| {
            let body: String = row.get(1)?;
            Ok((TaskId(row.get(0)?), body, row.get(2)?, row.get(3)?))
        })?;
        rows.map(|row| {
            let (task_id, body, origin, enqueued_at) = row?;
            Ok(QueuedLaunch { task_id, body: serde_json::from_str(&body)?, origin, enqueued_at })
        }).collect()
    }

    /// Queues a launch once: asking again keeps its place.
    pub fn enqueue_launch(&mut self, task_id: &TaskId, body: &serde_json::Value, origin: &str, now: i64) -> Result<()> {
        let body = serde_json::to_string(body)?;
        self.beside_the_domain(|conn| conn.execute(
            "INSERT INTO launch_queue(task_id,body,origin,enqueued_at) VALUES(?1,?2,?3,?4) ON CONFLICT(task_id) DO UPDATE SET body=excluded.body",
            rusqlite::params![task_id.0, body, origin, now],
        ))?;
        Ok(())
    }

    pub fn dequeue_launch(&mut self, task_id: &TaskId) -> Result<()> {
        self.beside_the_domain(|conn| conn.execute("DELETE FROM launch_queue WHERE task_id=?1", [&task_id.0]))?;
        Ok(())
    }

    pub fn forget_launch_plan(&mut self, task_id: &TaskId) -> Result<()> {
        self.conn.execute("DELETE FROM task_launch_plans WHERE task_id=?1", [&task_id.0])?;
        self.note_side_write();
        Ok(())
    }
    /// Every start Alondra tries again by itself: attempts so far and when next, by task.
    pub fn start_retries(&self) -> Result<std::collections::BTreeMap<TaskId, (u8, i64)>> {
        let mut trace = self.trace_live_read("start_retries");
        let mut query = self.conn.prepare("SELECT task_id,attempts,retry_at FROM start_retries")?;
        if let Some(trace) = &mut trace { trace.statement(); }
        let rows = query.query_map([], |row| { if let Some(trace) = &mut trace { trace.row(); } Ok((TaskId(row.get(0)?), (row.get::<_, i64>(1)?.clamp(1, 255) as u8, row.get(2)?))) })?;
        let values = rows.collect::<rusqlite::Result<_>>()?;
        if let Some(trace) = &mut trace { trace.complete(); }
        Ok(values)
    }
    pub fn set_start_retry(&mut self, task_id: &TaskId, retry: Option<(u8, i64)>) -> Result<()> {
        match retry {
            Some((attempts, at)) => self.conn.execute(
                "INSERT INTO start_retries(task_id,attempts,retry_at) VALUES(?1,?2,?3) ON CONFLICT(task_id) DO UPDATE SET attempts=excluded.attempts,retry_at=excluded.retry_at",
                params![task_id.0, i64::from(attempts), at])?,
            None => self.conn.execute("DELETE FROM start_retries WHERE task_id=?1", [&task_id.0])?,
        };
        self.note_side_write();
        Ok(())
    }
    /// The blocks an older daemon left on tasks it found without a launch plan: every task has one
    /// now, so they start again.
    pub fn forget_planless_blocks(&mut self) -> Result<usize> {
        let forgotten = self.conn.execute("DELETE FROM auto_launches WHERE reason='no_plan'", [])?;
        self.note_side_write();
        Ok(forgotten)
    }
    pub fn forget_auto_launch(&mut self, task_id: &TaskId) -> Result<()> {
        self.conn.execute("DELETE FROM auto_launches WHERE task_id=?1", [&task_id.0])?;
        self.note_side_write();
        Ok(())
    }
    /// Which of these tasks ever had a launch recorded, in one statement.
    pub fn launched_tasks<'a>(&self, tasks: impl IntoIterator<Item = &'a TaskId>) -> Result<std::collections::BTreeSet<TaskId>> {
        let mut trace = self.trace_live_read("launched_tasks");
        let ids = serde_json::to_string(&tasks.into_iter().map(|task| task.0.as_str()).collect::<Vec<_>>())?;
        let mut query = self.conn.prepare("SELECT DISTINCT task_id FROM model_decisions
            WHERE task_id IN (SELECT value FROM json_each(?1)) AND kind IN('launch','relaunch')")?;
        if let Some(trace) = &mut trace { trace.statement(); }
        let rows = query.query_map([ids], |row| { if let Some(trace) = &mut trace { trace.row(); } Ok(TaskId(row.get(0)?)) })?;
        let values = rows.collect::<rusqlite::Result<_>>()?;
        if let Some(trace) = &mut trace { trace.complete(); }
        Ok(values)
    }
    /// Whether a launch of this task was ever recorded.
    pub fn task_was_launched(&self, task_id: &TaskId) -> Result<bool> {
        let mut trace = self.trace_live_read("task_was_launched");
        if let Some(trace) = &mut trace { trace.statement(); }
        let value = self.conn.query_row("SELECT EXISTS(SELECT 1 FROM model_decisions WHERE task_id=?1 AND kind IN('launch','relaunch'))", [&task_id.0], |row| { if let Some(trace) = &mut trace { trace.row(); } row.get(0) })?;
        if let Some(trace) = &mut trace { trace.complete(); }
        Ok(value)
    }
    /// Whether Alondra launched this session: a launch of it was recorded, or its agent was assigned
    /// a task by Alondra's own launch path (launch, relaunch, automatic launch), which is what
    /// launches did before decisions were kept. An `assign_task` the orchestrator sent to a session
    /// of the user's is not one.
    pub fn launched_by_alondra(&self, agent_id: &str) -> Result<bool> {
        Ok(self.conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM model_decisions WHERE agent_id=?1 AND kind IN('launch','relaunch'))
                 OR EXISTS(SELECT 1 FROM command_audit WHERE json_extract(command,'$.kind')='assign_task' AND json_extract(command,'$.agent_id')=?1
                   AND json_extract(actor,'$.kind') IN('orchestrator','system') AND command_id LIKE 'orchestrator-tool-%')",
            [agent_id], |row| row.get(0))?)
    }
    pub fn task_closing(&self, task_id: &TaskId) -> Result<Option<TaskClosing>> {
        Ok(self.conn.query_row(TASK_CLOSING_SELECT_ONE, [&task_id.0], task_closing_from_row).optional()?)
    }
    pub fn task_closings(&self) -> Result<Vec<TaskClosing>> {
        let mut query = self.conn.prepare(TASK_CLOSING_SELECT_ALL)?;
        Ok(query.query_map([], task_closing_from_row)?.collect::<rusqlite::Result<_>>()?)
    }
    /// The closer's row for a task, created the first time it sees the task due for closing.
    pub fn begin_task_closing(&mut self, task_id: &TaskId, now: i64) -> Result<TaskClosing> {
        self.conn.execute("INSERT OR IGNORE INTO task_closings(task_id,since) VALUES(?1,?2)", params![task_id.0, now])?;
        self.note_side_write();
        self.task_closing(task_id)?.context("task closing row missing")
    }
    pub fn save_task_closing(&mut self, row: &TaskClosing) -> Result<()> {
        self.conn.execute(
            "UPDATE task_closings SET since=?2,failures=?3,last_error=?4,next_attempt=?5,attempted_cleaned_at=?6,rm_started_at=?7,problem_id=?8,ready_since=?9 WHERE task_id=?1",
            params![row.task_id.0, row.since, row.failures, row.last_error, row.next_attempt, row.attempted_cleaned_at, row.rm_started_at, row.problem_id, row.ready_since])?;
        self.note_side_write();
        Ok(())
    }
    /// Serializes removal with user-message admission in the same SQLite writer boundary.
    pub fn claim_task_removal(&mut self, task_id: &TaskId, now: i64) -> Result<bool> {
        let tx = self.conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let (state, _, _) = state_in(&self.cached, &tx)?;
        let Some(task) = state.tasks.get(task_id) else { return Ok(false) };
        if !task.cancelled() && task.wrap_up.work_merged.is_empty() && (!task.pending_user_inputs.is_empty() || !state.finished(task) || !state.in_cleanup(task)) {
            return Ok(false);
        }
        let claimed = tx.execute("UPDATE task_closings SET rm_started_at=?2 WHERE task_id=?1", params![task_id.0, now])? == 1;
        tx.commit()?;
        self.note_side_write();
        Ok(claimed)
    }
    pub fn post_merge_check(&self, task_id: &TaskId) -> Result<Option<PostMergeCheck>> {
        Ok(self.conn.query_row(
            "SELECT problem_id FROM post_merge_checks WHERE task_id=?1",
            [&task_id.0],
            |row| Ok(PostMergeCheck { problem_id: row.get(0)? }),
        ).optional()?)
    }
    pub fn forget_post_merge_check(&mut self, task_id: &TaskId) -> Result<()> {
        self.conn.execute("DELETE FROM post_merge_checks WHERE task_id=?1", [&task_id.0])?;
        self.note_side_write();
        Ok(())
    }
    pub fn forget_task_closing(&mut self, task_id: &TaskId) -> Result<()> {
        self.conn.execute("DELETE FROM task_closings WHERE task_id=?1", [&task_id.0])?;
        self.note_side_write();
        Ok(())
    }
    pub fn conn_for_test(&self) -> &Connection {
        &self.conn
    }
    /// A merge attempt a node claimed under the flow where nodes merged their own PRs.
    pub fn claim_as_node(&mut self, authorization: &str, agent: &str) {
        self.conn.execute("UPDATE merge_authorizations SET attempt='claimed',claimed_by=?2 WHERE id=?1", params![authorization, agent]).unwrap();
    }
    pub fn set_cancel_reason(&self, task_id: &TaskId, reason: &str) -> Result<()> {
        self.beside_the_domain(|conn| conn.execute("INSERT INTO task_cancel_reason(task_id,reason) VALUES(?1,?2) ON CONFLICT(task_id) DO UPDATE SET reason=excluded.reason",
            params![task_id.0, reason]))?;
        Ok(())
    }
    pub fn cancel_reasons(&self) -> Result<std::collections::BTreeMap<TaskId, String>> {
        let mut trace = self.trace_live_read("cancel_reasons");
        let mut query = self.conn.prepare("SELECT task_id,reason FROM task_cancel_reason")?;
        if let Some(trace) = &mut trace { trace.statement(); }
        let rows = query.query_map([], |row| { if let Some(trace) = &mut trace { trace.row(); } Ok((TaskId(row.get(0)?), row.get(1)?)) })?;
        let values = rows.collect::<rusqlite::Result<_>>()?;
        if let Some(trace) = &mut trace { trace.complete(); }
        Ok(values)
    }
    pub fn task_history(&self, task_id: &TaskId) -> Result<Vec<HistoryStep>> {
        let mut query = self.conn.prepare("SELECT a.at,h.state,h.summary FROM task_history h JOIN command_audit a ON a.revision=h.revision
            WHERE h.task_id=?1 ORDER BY h.revision")?;
        let rows = query.query_map([&task_id.0], |row| Ok(HistoryStep { at: row.get(0)?, state: row.get(1)?, summary: row.get(2)? }))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }
    /// When an outbox message was written and the kind of actor whose command wrote it
    /// (`user`, `orchestrator`, `agent` or `system`).
    pub fn message_origin(&self, id: i64) -> Result<Option<(i64, String)>> {
        Ok(self.conn.query_row(
            "SELECT a.at,coalesce(json_extract(a.actor,'$.kind'),'') FROM domain_messages m JOIN command_audit a ON a.revision=m.revision WHERE m.id=?1",
            [id], |r| Ok((r.get(0)?, r.get(1)?)),
        ).optional()?)
    }
    /// Whether a batch of the orchestrator that ended with its result was handed the notice of
    /// `interaction_id`: one only discarded, expired or still waiting was never read.
    pub fn orchestrator_notice_read(&self, interaction_id: &str) -> Result<bool> {
        Ok(self.conn.query_row("SELECT EXISTS(SELECT 1 FROM domain_messages m JOIN domain_outbox o ON o.message_id=m.id \
            WHERE m.recipient_kind='orchestrator' AND m.interaction_id=?1 AND o.state='handed')", [interaction_id], |r| r.get(0))?)
    }
    /// The notices for the orchestrator that left the outbox: handed to it, or given up.
    pub fn orchestrator_notices_out(&self) -> Result<Vec<String>> {
        let mut q = self.conn.prepare("SELECT DISTINCT m.interaction_id FROM domain_messages m JOIN domain_outbox o ON o.message_id=m.id \
            LEFT JOIN domain_message_user_targets u ON u.message_id=m.id \
            WHERE m.recipient_kind='orchestrator' AND u.message_id IS NULL AND m.interaction_id IS NOT NULL AND o.state IN('handed','discarded')")?;
        Ok(q.query_map([], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?)
    }

    pub fn pending_messages(&self) -> Result<Vec<OutboxMessage>> {
        let mut q=self.conn.prepare("SELECT m.id,CASE WHEN u.message_id IS NOT NULL THEN 'user' ELSE m.recipient_kind END,m.agent_id,m.task_id,m.interaction_id,m.message,o.state FROM domain_messages m JOIN command_audit a ON a.revision=m.revision JOIN domain_outbox o ON o.message_id=m.id LEFT JOIN domain_message_user_targets u ON u.message_id=m.id WHERE o.state IN('pending','retryable') ORDER BY a.at,m.id")?;
        Ok(q.query_map([], |r| {
            Ok(OutboxMessage {
                id: r.get(0)?,
                recipient_kind: r.get(1)?,
                agent_id: r.get(2)?,
                task_id: r.get(3)?,
                interaction_id: r.get(4)?,
                message: r.get(5)?,
                state: r.get(6)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?)
    }
    pub fn owes_node_a_message(&self, task: &TaskId) -> Result<bool> {
        Ok(self.conn.query_row("SELECT EXISTS(SELECT 1 FROM domain_messages m JOIN domain_outbox o ON o.message_id=m.id \
            WHERE m.task_id=?1 AND m.recipient_kind='agent' AND o.state IN('pending','retryable','dispatching') \
            AND NOT EXISTS(SELECT 1 FROM domain_message_user_targets u WHERE u.message_id=m.id))", [&task.0], |row| row.get(0))?)
    }
    /// The user notices of cards the orchestrator put during a pass that has not ended: they wait
    /// for its end, so a card the same pass settles or withdraws never reaches the phone.
    pub fn user_notices_in_open_passes(&self) -> Result<std::collections::BTreeSet<i64>> {
        let mut q = self.conn.prepare("SELECT DISTINCT m.id FROM domain_messages m JOIN domain_message_user_targets u ON u.message_id=m.id
            JOIN domain_outbox o ON o.message_id=m.id JOIN orchestrator_batch_effects e ON e.revision=m.revision
            JOIN orchestrator_batch_runs r ON r.run=e.run WHERE o.state IN('pending','retryable') AND r.ended=0")?;
        Ok(q.query_map([], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?)
    }
    /// Whether the user was already pushed any of these cards: its push left (or may have) and
    /// the record outlives a daemon restart.
    pub fn user_push_handed(&self, interaction_ids: &[InteractionId]) -> Result<bool> {
        let mut q = self.conn.prepare("SELECT EXISTS(SELECT 1 FROM domain_messages m JOIN domain_message_user_targets u ON u.message_id=m.id
            JOIN domain_outbox o ON o.message_id=m.id WHERE m.interaction_id=?1 AND o.state IN('handed','uncertain'))")?;
        for id in interaction_ids {
            if q.query_row([&id.0], |row| row.get::<_, bool>(0))? {
                return Ok(true);
            }
        }
        Ok(false)
    }
    /// What phones were already told before this user notice: the revision of the latest earlier
    /// push of the same card, and whether a notice of another card from the same change and
    /// Task already went out.
    pub fn user_push_history(&self, message_id: i64) -> Result<UserPushHistory> {
        let card_pushed_at = self.conn.query_row("SELECT MAX(e.revision) FROM domain_messages m JOIN domain_messages e
            ON e.interaction_id=m.interaction_id AND e.id<>m.id JOIN domain_message_user_targets u ON u.message_id=e.id
            JOIN domain_outbox o ON o.message_id=e.id WHERE m.id=?1 AND o.state IN('handed','uncertain')",
            [message_id], |row| row.get::<_, Option<i64>>(0))?;
        let sibling_pushed = self.conn.query_row("SELECT EXISTS(SELECT 1 FROM domain_messages m JOIN domain_messages e
            ON e.revision=m.revision AND e.ordinal<m.ordinal AND e.task_id IS m.task_id AND e.interaction_id IS NOT m.interaction_id
            JOIN domain_message_user_targets u ON u.message_id=e.id JOIN domain_outbox o ON o.message_id=e.id
            WHERE m.id=?1 AND o.state IN('handed','uncertain'))", [message_id], |row| row.get(0))?;
        Ok(UserPushHistory { card_pushed_at: card_pushed_at.map(|revision| revision as u64), sibling_pushed })
    }
    /// The latest user notice the push gate let through for each card, by its message id: what a
    /// phone was told about that card, and what the Mac app tells the user while it is not in front.
    pub fn handed_user_notices(&self, interaction_ids: &[InteractionId]) -> Result<Vec<(i64, InteractionId)>> {
        let mut q = self.conn.prepare("SELECT MAX(m.id) FROM domain_messages m JOIN domain_message_user_targets u ON u.message_id=m.id
            JOIN domain_outbox o ON o.message_id=m.id WHERE m.interaction_id=?1 AND o.state IN('handed','uncertain')")?;
        let mut notices = Vec::new();
        for id in interaction_ids {
            if let Some(message) = q.query_row([&id.0], |row| row.get::<_, Option<i64>>(0))? {
                notices.push((message, id.clone()));
            }
        }
        notices.sort();
        Ok(notices)
    }
    /// The orchestrator's messages stop ageing at `since`; an earlier hold stays.
    pub fn hold_orchestrator_messages(&mut self, since: i64) -> Result<()> {
        self.beside_the_domain(|conn| conn.execute("INSERT OR IGNORE INTO orchestrator_hold(singleton, since) VALUES(1, ?1)", [since]))?;
        Ok(())
    }

    pub fn release_orchestrator_messages(&mut self) -> Result<()> {
        self.beside_the_domain(|conn| conn.execute("DELETE FROM orchestrator_hold", []))?;
        Ok(())
    }

    /// Expire orchestrator inbox entries older than the supplied cutoff.
    /// User notifications share the `orchestrator` recipient kind but are
    /// distinguished by their user-target row and keep their own delivery policy.
    pub fn discard_expired_orchestrator_messages(&mut self, cutoff: i64) -> Result<usize> {
        let tx = self.conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        check_schema(&tx)?;
        let held = orchestrator_clock(&tx, i64::MAX)?;
        let cutoff = cutoff.min(held.saturating_sub(ORCHESTRATOR_MESSAGE_TTL_MS));
        let changed = tx.execute(
            "UPDATE domain_outbox SET state='discarded' WHERE state IN('pending','retryable') AND EXISTS (
                SELECT 1 FROM domain_messages m JOIN command_audit a ON a.revision=m.revision
                WHERE m.id=domain_outbox.message_id AND m.recipient_kind='orchestrator' AND a.at<?1
                AND NOT EXISTS (SELECT 1 FROM domain_message_user_targets u WHERE u.message_id=m.id)
            )",
            [cutoff],
        )?;
        tx.commit()?;
        if changed > 0 { self.note_side_write(); }
        Ok(changed)
    }
    pub fn set_message_created_at_for_test(&mut self, id: i64, at: i64) -> Result<()> {
        self.conn.execute(
            "UPDATE command_audit SET at=?1 WHERE revision=(SELECT revision FROM domain_messages WHERE id=?2)",
            params![at, id],
        )?;
        Ok(())
    }
    pub fn message_outbox_state_for_test(&self, id: i64) -> Result<String> {
        Ok(self.conn.query_row(
            "SELECT state FROM domain_outbox WHERE message_id=?1", [id], |row| row.get(0),
        )?)
    }
    pub fn claim_message(&mut self, id: i64) -> Result<Option<DeliveryClaim>> {
        self.claim_message_inner(id, false, None)
    }
    pub fn claim_orchestrator_message(&mut self, id: i64) -> Result<Option<DeliveryClaim>> {
        self.claim_message_inner(id, true, None)
    }
    pub fn orchestrator_delivery(&self, attempt_id: i64) -> Result<Option<String>> {
        Ok(self.conn.query_row("SELECT session_id FROM orchestrator_deliveries WHERE attempt_id=?1", [attempt_id], |r| r.get(0)).optional()?)
    }
    pub fn claim_orchestrator_message_at_for_test(
        &mut self,
        id: i64,
        now: i64,
    ) -> Result<Option<DeliveryClaim>> {
        self.claim_message_inner(id, true, Some(now))
    }
    fn claim_message_inner(
        &mut self,
        id: i64,
        expire_orchestrator: bool,
        test_now: Option<i64>,
    ) -> Result<Option<DeliveryClaim>> {
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        check_schema(&tx)?;
        let claimed = claim_in(&tx, id, expire_orchestrator, test_now)?;
        tx.commit()?;
        if claimed.changed() {
            self.note_side_write();
        }
        Ok(claimed.claim())
    }
    /// Claims the messages of one orchestrator batch in one transaction, with the session they are
    /// handed to, and issues the owner of that batch's run: nothing else issues one.
    pub fn claim_orchestrator_batch(
        &mut self,
        ids: &[i64],
        run: &str,
        session: &str,
        epoch: alondra_domain_model::DataEpoch,
    ) -> Result<(Vec<DeliveryClaim>, BatchOwner)> {
        self.claim_selected_orchestrator_batch(ids, run, session, epoch, None)
    }

    pub fn claim_selected_orchestrator_batch(
        &mut self, ids: &[i64], run: &str, session: &str,
        epoch: alondra_domain_model::DataEpoch,
        selection: Option<&alondra_daemon_engine_model::BatchSelection>,
    ) -> Result<(Vec<DeliveryClaim>, BatchOwner)> {
        self.orchestrator_write_fault("claim")?;
        if let Some(selection) = selection {
            let state = self.load()?;
            ensure!(selection.policy_revision == format!("{}:{}",state.account_config_version,state.model_profiles_version), "The account/model policy changed before the batch claim");
            if let Some(source) = &selection.account_status {
                ensure!(state.accounts.iter().find(|status| status.provider == selection.account.provider && status.id == selection.account.account).is_some_and(|current| current.sign_ins == source.sign_ins && current.email == source.email && current.billing == source.billing && current.native_identity == source.native_identity), "The native account identity changed before the batch claim");
            }
            let eligible = alondra_core::usage::eligible_account_keys(&state.account_order,&state.accounts,&state.account_usage,alondra_core::now_millis());
            ensure!(eligible.contains(&selection.account), "The selected subscription account is no longer eligible before the batch claim");
            let catalog = state.model_catalogs.iter().find(|catalog| catalog.account==selection.account && catalog.revision==selection.model.catalog_revision).context("The selected model catalog changed before the batch claim")?;
            let current = catalog.resolve(&alondra_core::model_selection::ModelCandidate { model:selection.model.model.model.clone(),reasoning_effort:selection.model.reasoning_effort.clone() }).map_err(anyhow::Error::msg)?;
            ensure!(current==selection.model,"The selected native model configuration changed before the batch claim");
        }
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        check_schema(&tx)?;
        let mut claims = vec![];
        let mut changed = false;
        let recorded = tx.execute("INSERT INTO orchestrator_batch_runs(run,session,data_epoch) VALUES(?1,?2,?3) ON CONFLICT(run) DO UPDATE SET session=excluded.session WHERE orchestrator_batch_runs.data_epoch=excluded.data_epoch AND (orchestrator_batch_runs.session IS NULL OR orchestrator_batch_runs.session=excluded.session)", params![run,session,epoch.0])?;
        ensure!(recorded == 1, "the claimed batch has a different native session or epoch");
        if let Some(selection) = selection {
            let encoded = serde_json::to_string(selection)?;
            let previous: Option<String> = tx.query_row("SELECT selection FROM orchestrator_batch_runs WHERE run=?1", [run], |row| row.get(0))?;
            ensure!(previous.as_ref().is_none_or(|previous| previous == &encoded), "A batch selection is immutable");
            tx.execute("UPDATE orchestrator_batch_runs SET selection=?2 WHERE run=?1", params![run,encoded])?;
        }
        for id in ids {
            let claimed = claim_in(&tx, *id, true, None)?;
            changed |= claimed.changed();
            if let Some(claim) = claimed.claim() {
                tx.execute(
                    "INSERT OR REPLACE INTO orchestrator_deliveries(attempt_id,session_id) VALUES(?1,?2)",
                    params![claim.attempt_id, session],
                )?;
                claims.push(claim);
            }
        }
        let owner = BatchOwner::issued(run, session, epoch);
        alondra_daemon_engine_model::faults::database_write(&tx, "claim_commit")?;
        tx.commit()?;
        if changed || recorded > 0 {
            self.note_side_write();
        }
        Ok((claims, owner))
    }
    pub fn finish_message(
        &mut self,
        attempt_id: i64,
        version: u64,
        state: alondra_core::delivery::State,
        reason: Option<&str>,
    ) -> Result<bool> {
        self.orchestrator_write_fault("delivery_finish")?;
        use alondra_core::delivery::State;
        let status = match state {
            State::Uncertain => "uncertain",
            State::Handed => "handed",
            State::Retryable => "retryable",
            State::Discarded => "discarded",
            State::Dispatching => anyhow::bail!("finish cannot dispatch"),
        };
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        check_schema(&tx)?;
        let message:Option<i64>=tx.query_row("SELECT message_id FROM delivery_attempts WHERE id=?1 AND version=?2 AND state='dispatching'",params![attempt_id,i64::try_from(version).context("delivery version overflow")?],|r|r.get(0)).optional()?;
        let Some(id) = message else { return Ok(false) };
        tx.execute("UPDATE delivery_attempts SET state=?3,version=version+1,reason=?4 WHERE id=?1 AND version=?2",params![attempt_id,i64::try_from(version).context("delivery version overflow")?,status,reason])?;
        tx.execute(
            "UPDATE domain_outbox SET state=?2 WHERE message_id=?1",
            params![id, status],
        )?;
        alondra_daemon_engine_model::faults::database_write(&tx, "delivery_commit")?;
        tx.commit()?;
        self.note_side_write();
        Ok(true)
    }
}




impl DomainStore {
    /// One bounded page of technical evidence. The message body remains in the
    /// domain projection; this API carries only IDs and delivery state.
    pub fn delivery_evidence_page(&self, after: i64) -> Result<Vec<DeliveryEvidenceItem>> {
        let mut q = self.conn.prepare(r#"SELECT a.id,a.message_id,a.state,o.state,a.version,a.reason,
            CASE WHEN u.message_id IS NOT NULL THEN 'user' ELSE m.recipient_kind END,
            m.task_id,m.interaction_id FROM delivery_attempts a
            JOIN domain_messages m ON m.id=a.message_id
            JOIN domain_outbox o ON o.message_id=a.message_id
            LEFT JOIN domain_message_user_targets u ON u.message_id=a.message_id
            WHERE a.id>?1 ORDER BY a.id LIMIT 101"#)?;
        Ok(q.query_map([after], |r| Ok(DeliveryEvidenceItem {
            attempt_id: r.get(0)?, message_id: r.get(1)?, state: r.get(2)?,
            current_state: r.get(3)?, version: r.get::<_, i64>(4)? as u64,
            reason: r.get(5)?, recipient_kind: r.get(6)?, task_id: r.get(7)?,
            interaction_id: r.get(8)?,
        }))?.collect::<rusqlite::Result<_>>()?)
    }

    /// Resolve exactly one uncertain attempt with the same durable transport
    /// receipt used by domain commands. No ambiguous batch is retried.
    pub fn resolve_uncertain_authenticated(
        &mut self, attempt_id: i64, expected_version: u64, epoch: &str,
        retry: bool, transport: TransportIdentity<'_>,
    ) -> std::result::Result<Value, StoreError> {
        let (sender, request_id, ciphertext_digest) = transport;
        let version = i64::try_from(expected_version)
            .map_err(|_| DomainError::new("invalid_input", "delivery version overflow"))?;
        if version < 1 || expected_version >= MAX_REVISION {
            return Err(DomainError::new("invalid_input", "invalid delivery version").into());
        }
        let tx = self.conn.transaction_with_behavior(TransactionBehavior::Immediate).map_err(anyhow::Error::from)?;
        check_schema(&tx)?;
        let current_epoch: String = tx.query_row(
            "SELECT data_epoch FROM domain_meta WHERE singleton=1", [], |r| r.get(0)).map_err(anyhow::Error::from)?;
        if current_epoch != epoch {
            return Err(DomainError::new("stale_epoch", "domain epoch changed").into());
        }
        let previous: Option<(Vec<u8>, String)> = tx.query_row(
            "SELECT digest,result FROM local_command_results WHERE sender=?1 AND request_id=?2",
            params![sender, request_id], |r| Ok((r.get(0)?, r.get(1)?))).optional().map_err(anyhow::Error::from)?;
        if let Some((digest, result)) = previous {
            if digest != ciphertext_digest {
                return Err(DomainError::new("idempotency_conflict", "request ID reused with different encrypted bytes").into());
            }
            return Ok(serde_json::from_str(&result)?);
        }
        let message_id: Option<i64> = tx.query_row(
            "SELECT a.message_id FROM delivery_attempts a JOIN domain_outbox o ON o.message_id=a.message_id \
             WHERE a.id=?1 AND a.version=?2 AND a.state='uncertain' AND o.state='uncertain'",
            params![attempt_id, version], |r| r.get(0)).optional().map_err(anyhow::Error::from)?;
        let Some(message_id) = message_id else {
            return Err(DomainError::new("delivery_uncertain", "uncertain delivery changed; refresh evidence").into());
        };
        if retry && expired_for_the_orchestrator(&tx, message_id, alondra_core::now_millis()).map_err(anyhow::Error::from)? {
            return Err(DomainError::new("delivery_expired",
                "This message to the orchestrator is more than 24 hours old, so Alondra no longer sends it: discard it instead").into());
        }
        let status = if retry { "retryable" } else { "discarded" };
        tx.execute("UPDATE delivery_attempts SET state=?3,version=version+1,reason='explicit_user_reconciliation' \
            WHERE id=?1 AND version=?2 AND state='uncertain'", params![attempt_id,version,status]).map_err(anyhow::Error::from)?;
        tx.execute("UPDATE domain_outbox SET state=?2 WHERE message_id=?1 AND state='uncertain'",
            params![message_id,status]).map_err(anyhow::Error::from)?;
        let result = json!({"attempt_id":attempt_id,"message_id":message_id,
            "version":expected_version+1,"state":status});
        tx.execute("INSERT INTO local_command_results(sender,request_id,digest,result) VALUES(?1,?2,?3,?4)",
            params![sender,request_id,ciphertext_digest.as_slice(),serde_json::to_string(&result)?]).map_err(anyhow::Error::from)?;
        tx.commit().map_err(anyhow::Error::from)?;
        self.note_side_write();
        Ok(result)
    }

    pub fn delivery_evidence(&self) -> Result<Vec<DeliveryEvidence>> {
        let mut q = self.conn.prepare(
            "SELECT id,message_id,state,version,reason FROM delivery_attempts ORDER BY id",
        )?;
        Ok(q.query_map([], |r| {
            Ok(DeliveryEvidence {
                attempt_id: r.get(0)?,
                message_id: r.get(1)?,
                state: r.get(2)?,
                version: r.get::<_, i64>(3)? as u64,
                reason: r.get(4)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?)
    }
    /// Resolve one uncertain attempt from the daemon's own recovery, where no
    /// transport receipt exists; a device's decision goes through the
    /// authenticated variant.
    pub fn resolve_uncertain(
        &mut self,
        attempt_id: i64,
        expected_version: u64,
        retry: bool,
    ) -> Result<bool> {
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        check_schema(&tx)?;
        let message:Option<i64>=tx.query_row("SELECT message_id FROM delivery_attempts WHERE id=?1 AND version=?2 AND state='uncertain'",params![attempt_id,i64::try_from(expected_version).context("delivery version overflow")?],|r|r.get(0)).optional()?;
        let Some(id) = message else { return Ok(false) };
        let status = if retry { "retryable" } else { "discarded" };
        tx.execute("UPDATE delivery_attempts SET state=?3,version=version+1,reason='explicit_user_reconciliation' WHERE id=?1 AND version=?2",params![attempt_id,i64::try_from(expected_version).context("delivery version overflow")?,status])?;
        tx.execute(
            "UPDATE domain_outbox SET state=?2 WHERE message_id=?1",
            params![id, status],
        )?;
        tx.commit()?;
        self.note_side_write();
        Ok(true)
    }
}

#[cfg(test)]
mod tests;
#[cfg(test)]
mod write_cost_tests;
#[cfg(test)]
mod pr_identity_tests;
#[cfg(test)]
mod branch_refresh_tests;
#[cfg(test)]
mod host_failures_tests;
#[cfg(test)]
mod provider_transition_tests;
#[cfg(test)]
mod whole_reads_tests;
pub mod retention_fixtures;
mod stored_journals;
mod stored_details;
mod ended_details;
#[path = "load_bench.rs"]
pub mod load_bench;
#[cfg(test)]
#[path = "acceptance_tests.rs"]
mod acceptance_tests;
#[cfg(test)]
#[path = "schedule_acceptance_tests.rs"]
mod schedule_acceptance_tests;
