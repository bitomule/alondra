// implements: github-reads
//! A scenario as it is written: one `scenario.toml` per case, a world, steps and the checkpoints
//! the steps pass through.

use crate::error::ScenarioError;
use serde::Deserialize;
use std::time::Duration;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Scenario {
    pub name: String,
    /// The pull request that fixed what the scenario reproduces; empty for a scenario of behaviour.
    #[serde(default)]
    pub fixes: Option<String>,
    /// The most virtual time the scenario may spend, as `30s`, `5m` or `4h`.
    pub max_virtual: String,
    #[serde(default)]
    pub world: World,
    #[serde(default, rename = "step")]
    pub steps: Vec<Step>,
    /// The folder of the case, which the transcripts its steps name are read from.
    #[serde(skip)]
    pub case: Option<std::path::PathBuf>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct World {
    /// The clients whose views a checkpoint reads.
    #[serde(default = "World::default_clients")]
    pub clients: Vec<String>,
    #[serde(default = "World::default_langs")]
    pub langs: Vec<String>,
    /// `owner/name` of the repository whose pull requests the scenario opens.
    #[serde(default = "World::default_repository")]
    pub repository: String,
    /// The Claude accounts set up in Settings, by id, each signed in: `default` is Claude's own.
    #[serde(default = "World::default_accounts")]
    pub accounts: Vec<String>,
    /// The Claude accounts read the conversations of their own folder only: none resumes a
    /// session another one started. By default they all read the same conversations.
    #[serde(default)]
    pub separate_conversations: bool,
    /// The daemon runs the orchestrator, whose batches run on the Claude of the scenario. Without
    /// it, the scenario does by hand what the orchestrator would.
    #[serde(default)]
    pub orchestrator: bool,
    /// A merge leaves a squash commit on the base branch of the repository's `origin`.
    #[serde(default)]
    pub squash_merges: bool,
    /// The user turned on moving a node to another account when its own runs out. Off by default,
    /// as on a new Mac.
    #[serde(default)]
    pub moving: bool,
    /// The release the daemon runs until an `update` installs this one.
    #[serde(default = "alondra_engine_sdk::sdk_owner::backend::this_release")]
    pub release: String,
    /// The context window, in tokens, Claude's catalog gives its model; none by default, as it
    /// gives none today.
    #[serde(default)]
    pub context_window: Option<u64>,
    /// The daemon looks, after every change, for open tasks whose start went wrong and puts them in
    /// front of the user (`start_retries::react`), as its loop of automatic launches does on a Mac.
    /// Off by default: a scenario's daemon starts no task by itself, and that loop only runs there.
    #[serde(default)]
    pub start_watch: bool,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HomeFile {
    pub path: String,
    pub text: String,
}

/// A file of a spec proposal: the whole new text, or none to remove it.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProposedFile {
    pub path: String,
    #[serde(default)]
    pub text: Option<String>,
    /// A mockup: a file of the task's worktree Alondra reads and keeps.
    #[serde(default)]
    pub source: Option<String>,
    /// Instead of text, a synthetic PNG of this width and height.
    #[serde(default)]
    pub png: Option<[u32; 2]>,
}

impl ProposedFile {
    /// What the file holds: its text, or its synthetic PNG.
    pub fn bytes(&self) -> Option<Vec<u8>> {
        self.png.map(synthetic_png).or_else(|| self.text.as_ref().map(|text| text.clone().into_bytes()))
    }
}

fn yes() -> bool {
    true
}

/// The signature and header of a PNG of that size: all a mockup or a capture is read by.
pub fn synthetic_png([width, height]: [u32; 2]) -> Vec<u8> {
    let mut bytes = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec();
    bytes.extend(width.to_be_bytes());
    bytes.extend(height.to_be_bytes());
    bytes.extend([8, 6, 0, 0, 0]);
    bytes
}

impl Step {
    /// The `do` of the step, as a scenario names it.
    pub fn name(&self) -> String {
        crate::timing::kind(self).chars().enumerate().fold(String::new(), |mut name, (index, c)| {
            if c.is_ascii_uppercase() && index > 0 {
                name.push('_');
            }
            name.push(c.to_ascii_lowercase());
            name
        })
    }

    fn one() -> u32 {
        1
    }

    fn server_error() -> String {
        "server_error".into()
    }
    fn default_account() -> String {
        World::default_account()
    }
    fn from_user() -> bool {
        true
    }
}

impl World {
    fn default_clients() -> Vec<String> {
        vec!["ios".into(), "tui".into()]
    }
    fn default_langs() -> Vec<String> {
        vec!["es".into(), "en".into()]
    }
    fn default_repository() -> String {
        "demo/app".into()
    }
    fn default_accounts() -> Vec<String> {
        vec![Self::default_account()]
    }
    fn default_account() -> String {
        alondra_core::accounts::AccountId::DEFAULT.into()
    }
}

impl Default for World {
    fn default() -> Self {
        Self {
            clients: Self::default_clients(),
            langs: Self::default_langs(),
            repository: Self::default_repository(),
            accounts: Self::default_accounts(),
            orchestrator: false,
            separate_conversations: false, squash_merges: false,
            moving: false,
            release: alondra_engine_sdk::sdk_owner::backend::this_release(),
            context_window: None,
            start_watch: false,
        }
    }
}

/// A task of a request that may stand on a pull request another task delivered.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StackOn {
    pub upstream: String,
    pub presentation: String,
    pub pr: u64,
}

/// One check a `record_validations` step records.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ValidationResultStep {
    pub subject: String,
    pub check: String,
    pub verdict: String,
    #[serde(default)]
    pub evidence: Vec<String>,
}

#[derive(Debug, Deserialize)]
#[serde(tag = "do", rename_all = "snake_case", deny_unknown_fields)]
pub enum Step {
    /// The user asks for something from the app's new request screen, and the orchestrator makes
    /// the first task of it.
    Request { text: String, task: String, title: String },
    /// The user asks for something from the app's new request screen, and leaves it to the
    /// orchestrator: `request:last` names its screen.
    NewRequest { text: String },
    /// Every batch the orchestrator starts from now on ends before Claude says anything, as long
    /// as `broken`.
    OrchestratorBroken { #[serde(default = "yes")] broken: bool },
    /// A further task of the request, optionally stacked on a pull request of an earlier one,
    /// waiting for the earlier tasks of `after`, or carrying on the task `continues` names.
    Task { id: String, title: String, #[serde(default)] stack_on: Option<StackOn>, #[serde(default)] after: Vec<String>, #[serde(default)] continues: Option<String> },
    /// The orchestrator cancels `task`, as `cancel_task` does, saying why when `reason` does. With
    /// `refused`, the daemon must turn it down with that code.
    OrchestratorCancel { task: String, #[serde(default)] reason: Option<String>, #[serde(default)] refused: Option<String> },
    /// The orchestrator sets what `task` depends on to the tasks `on` names, as `set_dependencies`
    /// does, saying why when `reason` does.
    OrchestratorDependencies { task: String, on: Vec<String>, #[serde(default)] reason: Option<String> },
    /// The node of `task` declares that it waits for the tasks `on` names, as `wait_for_tasks` does.
    /// With `refused`, the daemon must turn it down with that code.
    WaitForTasks { task: String, on: Vec<String>, #[serde(default)] refused: Option<String> },
    /// The orchestrator gives `task` a node of its own again, as a launch does. With `refused`, the
    /// daemon must turn it down with that code.
    OrchestratorAssign { task: String, #[serde(default)] refused: Option<String> },
    /// The node of `task` registers a pull request it opened, by the scenario's repository or by
    /// `repository` when it names it at another address. With `worktree`, it names its worktree of
    /// that repository and the branch checked out there, as `register_pr`'s `worktree` does.
    RegisterPr { task: String, number: u64, #[serde(default)] repository: Option<String>, #[serde(default)] worktree: bool },
    /// The node of `task` presents the pull requests as its result, and `text` when it says what it
    /// delivers in words. With `refused`, the daemon must turn the delivery down with that code, and
    /// nothing is presented.
    Present { task: String, id: String, #[serde(default)] prs: Vec<u64>, #[serde(default)] text: Option<String>, body: String, #[serde(default)] refused: Option<String>,
        /// Files of the task's worktree the result attaches, each inside a folder named `files`.
        #[serde(default)] attachments: Vec<String>,
        /// Point 1 of the approved plan, marked done with each of these scenarios as its evidence.
        #[serde(default)] scenarios: Vec<String>,
        /// Point 1 of the approved plan, marked done with each of these links as its evidence.
        #[serde(default)] links: Vec<String>,
        /// Texts the refusal says.
        #[serde(default)] says: Vec<String>,
        /// Texts the refusal does not say.
        #[serde(default)] omits: Vec<String>,
        /// A PR whose commit on GitHub now the refusal names.
        #[serde(default)] naming_head: Option<u64>,
        /// What the agent says it decided without asking; none at all with `unsaid`.
        /// A validator sends none.
        #[serde(default)] own_decisions: Vec<alondra_domain_model::OwnDecision>,
        #[serde(default)] unsaid: bool },
    /// The node of `task` asks the user `body` on the card `id`, to answer in writing, and waits
    /// on it: the turn that ends next ends on that question. With `replaces`, the card takes the
    /// place of that open one.
    Ask { task: String, id: String, title: String, body: String, #[serde(default)] replaces: Option<String> },
    /// The node of `task` tells the pull request is ready for others to stack on.
    StackReady { task: String, presentation: String, pr: u64 },
    /// The task starts on Codex: the daemon launches its node as it does in production, and the
    /// host it starts plays the first of `transcripts`. A host that ends, and the one that takes
    /// its place, each play the next.
    CodexNode { task: String, transcripts: Vec<String> },
    /// The task starts on Antigravity, as `CodexNode` starts it on Codex: each host the daemon starts
    /// plays the next of `transcripts`, the frames the Antigravity host passes on from `agy acp`.
    /// The `agy` of each starts Alondra's tools, but for the transcripts `without_tools` names. With
    /// `key_account`, the node runs on that named account, which has a Gemini API key of its own.
    AntigravityNode { task: String, transcripts: Vec<String>, #[serde(default)] without_tools: Vec<String>, #[serde(default)] key_account: Option<String> },
    /// The user saves another key for the Antigravity account `account` in Accounts, and its check
    /// reads it signed in, as `agy` does with any key.
    SaveKey { account: String },
    /// `codex_node`, on Claude: each host the daemon starts for the task plays the next of
    /// `transcripts`, whose provider is `claude`. A scenario plays the hosts of one provider.
    ClaudeNode { task: String, transcripts: Vec<String> },
    /// The domain refuses the next turn end a host reports, whole: neither the end of the turn nor
    /// the runtime fact that would record it alone is applied.
    RefuseTurnEnd,
    /// `turns` turns of the orchestrator end handled, one after the other: each read every message
    /// waiting for it, and what it still owes the nodes is settled, as the daemon does after each.
    OrchestratorTurnEnds { #[serde(default = "Step::one")] turns: u32 },
    /// Something happens on GitHub.
    Github(GithubChange),
    /// The user presses `action` (a verb of the action ids: `merge`, `accept`, `changes`...) on the
    /// card of the presentation, as the app does it from the view.
    Press { presentation: String, action: String, #[serde(default)] text: Option<String>, #[serde(default)] screen: Option<String> },
    /// The node of `task` starts on Claude, on `account`, as a launch in production starts it and records the decision to launch it: the
    /// daemon starts its SDK host, which takes the task's first input as a turn. With `model`, the
    /// task runs that model of the account's catalog, as a launch that resolved its selection. With
    /// `stages`, the orchestrator chose stages for the task in its launch plan: the node starts as
    /// its author, which plans it, and a new node implements the plan the user approves.
    Node {
        task: String, #[serde(default = "Step::default_account")] account: String, #[serde(default)] model: Option<String>,
        #[serde(default)] stages: bool,
        /// The node starts in the worktree the scenario made for `task`, as a node does in production.
        #[serde(default)] in_worktree: bool,
    },
    /// The conversation of the node of `task` holds `tokens` from now on, and its hosts' answers say
    /// what each request read from the prompt cache and wrote to it.
    Conversation { task: String, tokens: u64 },
    /// The turn of the node of `task` ends: on the error the API answers while it fails for the
    /// node's account, with Claude's answer otherwise. A node with an input waiting takes it next.
    TurnEnd { task: String },
    /// The node of `task` starts `command` in the background in the turn it has running, and the
    /// command runs on until the case ends.
    Background { task: String, command: String },
    /// Claude Code loses the response it was reading in the turn of the node of `task`, as when the
    /// Mac sleeps mid-response: it reports the API error and goes on with the same turn. With
    /// `marked_failed`, the result of that turn still says it failed.
    LostResponse { task: String, #[serde(default)] marked_failed: bool },
    /// The turn of the node of `task` ends on this error of the SDK's (`sdk-errors.json`), whatever
    /// the API does for others.
    ApiError { task: String, error: String, #[serde(default)] status: Option<u16> },
    /// Claude's API fails every turn with this error, for every account, until `provider_up`; only
    /// the turns of `tasks` when it names any. A turn that starts meanwhile ends on it at once.
    /// `detail` is Claude Code's finer code of the error (`connection_failed`: this Mac cannot
    /// reach the API) and `said` what Claude Code writes of it. A usage limit refuses `without_reset`
    /// when it says nothing of when it resets.
    ProviderDown {
        #[serde(default = "Step::server_error")] error: String, #[serde(default)] status: Option<u16>, #[serde(default)] tasks: Vec<String>,
        #[serde(default)] detail: Option<String>, #[serde(default)] said: Option<String>,
        #[serde(default)] without_reset: bool,
    },
    ProviderUp,
    /// The sign-in of `account` expired: Claude says it is signed out, and every turn on it ends on
    /// `authentication_failed`. Other accounts go on.
    LoginExpired { #[serde(default = "Step::default_account")] account: String },
    /// The user signed in to `account` again. With `recorded`, Claude also writes in the account's
    /// folder when that session worked.
    LoginRestored { #[serde(default = "Step::default_account")] account: String, #[serde(default)] recorded: bool },
    /// The weekly limit of `account` refuses every turn on it, and resets `resets_in` from now; its
    /// usage reading says its week is used up.
    WeeklyLimit { account: String, resets_in: String },
    /// The usage reading of `account` says it used `used` (0 to 1) of its week from now on.
    WeeklyUsage { account: String, used: f64 },
    /// The user moves `task` to `account` from the task's screen, as `alondra move` does.
    MoveTask { task: String, account: String },
    /// The process of the SDK host of `task` dies.
    HostExit { task: String },
    /// The user presses `action` (`pause`, `resume`...) that the task's screen offers for `task` or
    /// its node; `option` picks one of the action's options, as a menu does (`claude/work` of `move_task`).
    PressTask { task: String, action: String, #[serde(default)] option: Option<String> },
    /// The user sets how many nodes work at once.
    NodeLimit { count: u32 },
    /// The Mac's own disk has `usable` GB from now on, `free` of them free right now (the rest
    /// macOS can purge), and the nodes of `project` took these `peaks`, in GB: the gate reserves
    /// the disk for the nodes as on a Mac whose builds it measured.
    Disk { usable: f64, free: f64, project: String, peaks: Vec<f64> },
    /// The volume mounted at `/Volumes/<name>`, other than the Mac's own disk, has `free` GB from
    /// now on.
    BuildDisk { name: String, free: f64 },
    /// The node of `task` says it waits for the disk because it could not write `path`, as
    /// `wait_for_machine` does.
    WaitForDisk { task: String, path: String },
    /// The node of `task` says it waits for the MCP server `server`, as `wait_for_mcp` does.
    WaitForMcp { task: String, server: String },
    /// The node of `task` hands Alondra one command in the call `call`, as `run_command` does: a
    /// command of the runner's own, which runs until `command_ends` names the call.
    RunCommand { task: String, call: String },
    /// The command of the call `call` of `task` ends with exit 0, and the step ends once the daemon
    /// recorded its end.
    CommandEnds { task: String, call: String },
    /// The user presses Connect on the card of the tasks that wait for an MCP server, whose id
    /// starts with `card`, as the apps do: the daemon must answer at once with a page to sign in
    /// at, `opens` when the case names it.
    McpConnect { card: String, #[serde(default)] opens: Option<String> },
    /// The user presses Reconnect on that card, as the apps do.
    McpReconnect { card: String },
    /// The user writes to the node of `task` from the task's screen of the app; with
    /// `from_user = false`, the orchestrator tells it instead.
    Tell { task: String, text: String, #[serde(default = "Step::from_user")] from_user: bool },
    /// The node of `task` reads the oldest message the user wrote to it that it has not read, in
    /// the turn it has running: the input that message became must still be waiting.
    ReadMessage { task: String },
    /// The node of `task` says it cleaned up after its task, as `cleanup_done` does, and which
    /// points of its approved plan it will not do. With `refused`, the daemon must turn it down with
    /// that code.
    CleanupDone { task: String, #[serde(default)] not_done: Vec<alondra_domain_model::PointNotDone>, #[serde(default)] refused: Option<String> },
    /// The node of `task` declares the work it runs after its pull request merges, as
    /// `post_merge_work` does with `reason`; without it, the node says that work ended.
    PostMergeWork { task: String, #[serde(default)] reason: Option<String> },
    /// The node of `task` ended and Alondra recorded it.
    NodeEnd { task: String },
    /// The daemon goes as a crash takes it and starts again over the same home: the SDK hosts
    /// run on, and the new daemon takes them over. The hosts of the tasks of `lose` die with it,
    /// and no new host can start for those tasks until `host_can_start`. Those of them also in
    /// `full_disk` die as a full disk left one: their journal ends with their last event twice.
    /// The hosts of the tasks of `uncertain` live on with their storage marked uncertain.
    Restart { #[serde(default)] lose: Vec<String>, #[serde(default)] full_disk: Vec<String>, #[serde(default)] uncertain: Vec<String> },
    /// The daemon is replaced by this release, which installs its own host: the hosts the older
    /// release started run on, and the new daemon takes them over or refuses them.
    Update,
    /// The thread that owns the host of `task` panics, as a fault in its own code does: its host runs
    /// on, and the step ends once the daemon settled what follows.
    OwnerPanics { task: String },
    /// A new host can start for `task` again.
    HostCanStart { task: String },
    /// Claude's profile no longer has the history of the sessions of `task`: a host that resumes
    /// one fails before Claude starts, as Claude Code does.
    HistoryLost { task: String },
    /// Claude Code can no longer open any session of `task`, though its transcripts are still on
    /// disk: a host that resumes one ends before Claude says anything.
    SessionUnopenable { task: String },
    /// Claude exits as soon as a host of `task` starts it, in any session, as long as `broken`. With
    /// `starts`, it does so only the next `starts` times and works from then on.
    ClaudeBroken { task: String, #[serde(default = "yes")] broken: bool, #[serde(default)] starts: Option<u32> },
    /// Alondra refuses to launch every host of `task`, in any session, for its startup data, as one
    /// over the host's limit is, as long as `refused`.
    LaunchRefused { task: String, #[serde(default = "yes")] refused: bool },
    /// No host of `task` that starts a new session can start, as long as `unstartable`: one that
    /// resumes a session still starts. A change of session of `task`
    /// stays half made meanwhile, the host of the earlier session ended and its new one not started.
    NewSessionUnstartable { task: String, #[serde(default = "yes")] unstartable: bool },
    /// The folder of the worktree of `task` is deleted from disk, as `rm -rf` leaves it: git still
    /// records it. With `branch`, git forgets the record and the task's branch is deleted too. With
    /// `leaves`, a program that was still writing then makes the folder again with only that file.
    DeleteWorktree { task: String, #[serde(default)] branch: bool, #[serde(default)] leaves: Option<String> },
    /// Another program adds the linked worktree `name` to the repository of the worktree of `task`,
    /// in its `.claude/worktrees`, on a new branch at `main`, as a release does: no task records it.
    UnrecordedWorktree { task: String, name: String },
    /// Another program locks the worktree of `task` in git, as a release does with its own; with
    /// `locked = false`, it takes that lock off.
    LockWorktree { task: String, #[serde(default = "Expect::shown")] locked: bool },
    /// The user presses the option `option` of the card the daemon shows for `task` whose id starts
    /// with `card`, as the app does it from the view.
    Answer { card: String, option: String, #[serde(default)] text: Option<String> },
    /// The phone keeps on its screen the home as it reads it now.
    KeepHome,
    /// The user presses `option` of the card whose id starts with `card` on the home the phone kept
    /// (`keep_home`), and the daemon answers with `stamp`.
    AnswerKept { card: String, option: String, stamp: String },
    /// The orchestrator tells the user something, as `publish_information` does: a card `card`
    /// with this title and body, under no request.
    Inform { card: String, title: String, body: String },
    /// The orchestrator asks the user, as `request_action` does, to do `title` for `task`: a card
    /// `card` scoped to that task. With `refused`, the daemon must turn it down with that code, and
    /// nothing is shown.
    OrchestratorAction { task: String, card: String, title: String, #[serde(default)] refused: Option<String> },
    /// The orchestrator settles the case of the stopped node of `task`, as `settle_stall` does:
    /// with `text`, the instruction the node gets; with `close`, the close an older version
    /// offered. With `refused`, the daemon must turn it down with that code.
    SettleStall { task: String, #[serde(default)] text: Option<String>, #[serde(default)] close: Option<String>, #[serde(default)] refused: Option<String> },
    /// The user opens the card `card` of the home and keeps it open: the next `reply` to it is sent
    /// from what it showed then, whatever became of the card since.
    OpenCard { card: String },
    /// The user writes `text` in the reply field of the card `card` of the home, as the app does.
    /// With `replaced_by`, the daemon must answer that the card is no longer available and name the
    /// card that waits instead.
    Reply { card: String, text: String, #[serde(default)] replaced_by: Option<String> },
    /// Files of the daemon's home are written as another process of the Mac writes them, each
    /// whole at once: every `path` is relative to the home and stays inside it.
    WriteHome { #[serde(rename = "file")] files: Vec<HomeFile> },
    /// The worktree Alondra makes for `task`: a linked worktree of a new repository, in its
    /// `.claude/worktrees`, holding `files`, and `outside_link`, a link to a folder outside it.
    /// With `from`, the node of `task` enters the worktree of that other task instead. With
    /// `beside`, the worktree is another one of that task's repository, from its `main` there.
    /// With `base`, those files are committed on the repository's `main` before the worktree
    /// branches from it.
    Worktree { task: String, #[serde(default)] files: Vec<String>, #[serde(default)] outside_link: Option<String>, #[serde(default)] from: Option<String>, #[serde(default)] beside: Option<String>,
        #[serde(default)] base: Vec<HomeFile>,
        /// `main` also holds the ledger entries the spec engine owes for `base`, as a validated
        /// `main` does.
        #[serde(default)] ledger: bool,
        /// The repository has a remote `origin`, a bare repository its `main` is pushed to: the
        /// PRs' branches are its branches, a `push` pushes there, and GitHub says whether a PR
        /// conflicts as git merges its branch into its base there.
        #[serde(default)] origin: bool,
        /// Files written into the worktree that no commit holds, such as the image a mockup is
        /// proposed from.
        #[serde(default)] images: Vec<ProposedFile> },
    /// The node of `task` opens a worktree of `repository`, another repository than the scenario's,
    /// as EnterWorktree does from a checkout of it: a new repository whose `origin` is `repository`
    /// on GitHub and whose `base` branch GitHub reports at its first commit, with `files` committed
    /// on the branch `branch` the worktree is on. With `made_by_node`, the node made it itself with
    /// `git worktree add` and Alondra records nothing of it.
    OtherRepository { task: String, repository: String, branch: String, base: String, files: Vec<ProposedFile>, #[serde(default)] made_by_node: bool },
    /// The node of `task` proposes the specs of its plan, as `propose_specs` does. With `refused`,
    /// the daemon must turn it down with that code.
    ProposeSpecs { task: String, level: String, files: Vec<ProposedFile>, #[serde(default)] refused: Option<String> },
    /// The user opens the editor of the proposed specs of `task`, picks `item` (the title of a spec,
    /// scenario or decision it lists to edit) and saves its form with `fields` over what it shows.
    EditSpec { task: String, item: String, fields: serde_json::Map<String, serde_json::Value> },
    /// The node of `task` asks for a change of its approved specs, as `request_spec_change` does.
    RequestSpecChange { task: String, reason: String },
    /// The implementer of `task` says its work is ready to validate, as `ready_for_validation`
    /// does; with `refused` the daemon must turn it down with that code.
    ReadyForValidation { task: String, #[serde(default)] refused: Option<String>,
        /// What the implementer says it decided without asking; none at all with `unsaid`.
        #[serde(default)] own_decisions: Vec<alondra_domain_model::OwnDecision>,
        #[serde(default)] unsaid: bool },
    /// The validator of `task` records what one check found, as `record_validation` does: on a
    /// Probata project a judgment goes to its ledger first.
    RecordValidation { task: String, subject: String, check: String, verdict: String, #[serde(default)] evidence: Vec<String>, refused: Option<String> },
    /// The validator of `task` records the results of several checks in one call, as
    /// `record_validation` does with `results`.
    RecordValidations { task: String, results: Vec<ValidationResultStep>, refused: Option<String> },
    /// The validator of `task` ends its round without delivering, as `end_validation` does.
    EndValidation { task: String, findings: String },
    /// The node of `task` writes, for everything the spec engine lists as not validated in its
    /// worktree, the ledger entry `spec_run` and `record_validation` would write with
    /// verdict met, and commits it with `message`.
    SpecLedger { task: String, message: String },
    /// The node of `task` runs `alondra spec run` for every suite the spec engine lists as not
    /// passed in its worktree, each passing: it writes the entry each run writes and commits them
    /// with `message`. With every suite passed it writes and commits nothing.
    SpecRun { task: String, message: String },
    /// The node of `task` writes `files` in its worktree and commits them, with `message`; a file
    /// without text is removed.
    Commit { task: String, files: Vec<ProposedFile>, message: String },
    /// The node of `task` pushes the commit its worktree is on to PR `number`: the PR's head on
    /// GitHub becomes that commit.
    Push { task: String, number: u64 },
    /// Someone else commits `files` on `main` of the remote of the repository of `task`, with
    /// `message`, and with the ledger entries `ledger` says: `owed`, those the spec engine owes on
    /// `main` after `files`; `task`, those the worktree of `task` holds that `main` does not, each
    /// written as `main` writes it, with a line of its own on top; `own`, the same entries with
    /// every fingerprint replaced by one that only `main` recorded.
    OriginCommit { task: String, #[serde(default)] files: Vec<ProposedFile>, message: String, #[serde(default)] ledger: Option<MainLedger> },
    /// The worktree of `task` moves to the revision `to` without moving any PR.
    Checkout { task: String, to: String },
    /// The node of `task` fetches `main` from the remote of its repository and merges it into its
    /// worktree with a merge commit, with `message`. A conflict in the specs ledger takes `main`'s
    /// entry, as the repository's rule says; any other conflict fails the step.
    MergeMain { task: String, message: String },
    /// The node of `task` asks permission to run `command` in Bash from `cwd`, a folder of the
    /// task's worktree (its top when absent), as Claude Code asks; `request` names the request.
    Permission { task: String, request: String, command: String, #[serde(default)] cwd: Option<String> },
    /// The node of `task` asks to leave plan mode with `plan`, as Claude Code's `ExitPlanMode` asks;
    /// `request` names the request. Its turn goes on until a `turn_end`.
    Plan { task: String, request: String, plan: String },
    /// Virtual time passes.
    Advance { by: String },
    /// The daemon runs until nothing changes for a while.
    Rest { max: String },
    Checkpoint(Checkpoint),
}

/// The ledger entries a commit on the remote's `main` holds besides its files.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum MainLedger {
    Owed,
    Task,
    Own,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ChecksState {
    Running,
    Finished,
}

#[derive(Debug, Deserialize)]
#[serde(tag = "event", rename_all = "snake_case", deny_unknown_fields)]
pub enum GithubChange {
    /// With `repository`, the PR is of that repository, from the branch `head` of the task's
    /// worktree of it (`other_repository`), at the commit that branch is on.
    OpenPr { number: u64, head: String, base: String, #[serde(default)] draft: bool, #[serde(default)] repository: Option<String> },
    /// The PR leaves draft, as `gh pr ready` does.
    MarkReady { number: u64 },
    /// The node writes `body` as the PR's description.
    Describe { number: u64, body: String },
    MergeExternally { number: u64 },
    CloseExternally { number: u64 },
    /// Someone pushes to the PR's branch: its head on GitHub moves, and the node still names the
    /// commit it knew when it registers it.
    Advance { number: u64 },
    /// The node of `task` checks out `branch` in its worktree: the open pull request from it is the
    /// one Alondra finds there.
    CheckOut { task: String, branch: String },
    /// The repository moves to `to`: its pull requests keep their numbers, and the old name
    /// redirects to the new one.
    MoveRepository { to: String },
    /// Someone creates the repository `repository` again, under a name that held a moved or deleted
    /// one, and opens a pull request `number` there: the old name no longer redirects, and the
    /// numbers start again.
    ReuseName { repository: String, number: u64, head: String, base: String },
    /// The base asks for a review the PR has not got: GitHub blocks its merge.
    RequireReview { number: u64 },
    /// The review arrives: GitHub lets the PR merge.
    ApproveReview { number: u64 },
    /// GitHub works out again whether the PR can merge: it answers that it does not know yet.
    Computing { number: u64 },
    /// GitHub has worked it out: the PR can merge. Nothing else tells anyone.
    Computed { number: u64 },
    /// The PR conflicts with its base branch.
    Conflict { number: u64 },
    /// The PR's conflicts are resolved: nothing the base requires is missing.
    Resolve { number: u64 },
    /// The checks of the PR's last commit run or finished, with `failed` those that failed and
    /// `required` those its base requires.
    Checks { number: u64, run: ChecksState, #[serde(default)] failed: Vec<String>, #[serde(default)] required: Vec<String> },
    /// The account spends GitHub's rate limit: GitHub refuses every call for `lasts`, a duration.
    RateLimit { lasts: String },
    /// GitHub refuses GraphQL for `lasts`, a duration, and answers REST.
    HoldGraphql { lasts: String },
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Checkpoint {
    pub name: String,
    /// The views read: `home`, `tasks`, `task:<id>`.
    #[serde(default)]
    pub screens: Vec<String>,
    /// Whether the pushes sent since the last checkpoint are compared.
    #[serde(default)]
    pub pushes: bool,
    /// Whether the gauges of the screens read the accounts as the settled daemon holds them. The
    /// sample of the Mac takes the accounts when it is published, and a usage probe that woke at
    /// the same instant of the clock commits before or after that, as the threads run: a
    /// checkpoint that follows a probe sets this to read what the daemon holds, not what won.
    #[serde(default)]
    pub settled_accounts: bool,
    #[serde(default)]
    pub expect: Vec<Expect>,
}

/// What the case itself asserts: the thing the bug broke, in words a reader checks at a glance.
#[derive(Debug, Deserialize)]
#[serde(tag = "check", rename_all = "snake_case", deny_unknown_fields)]
pub enum Expect {
    /// Two TUI windows sharing a paired identity keep their signed long polls open.
    SharedTuiFeed { max_requests: u64, max_verifications: usize },
    /// The calls Alondra made to GitHub that change something, in order, as `gh` is typed.
    GhCalls { calls: Vec<String> },
    PrMergedInto { pr: u64, branch: String },
    /// The calls that read pull requests GitHub got since the case started: at least `min`, at most `max`.
    GithubReads { min: u64, max: u64 },
    /// Pull request `pr` of `repository` is `state` (`open`, `closed` or `merged`) on GitHub.
    PrStateIn { repository: String, pr: u64, state: alondra_domain_model::PrState },
    /// The searches of open PRs and reads of their branches the daemon made, in order.
    SweepReads { reads: Vec<String> },
    TaskState { task: String, state: alondra_domain_model::TaskState },
    /// Pull request `pr` of the scenario's repository belongs to `task`.
    PrOwner { pr: u64, task: String },
    /// `task` holds `records` open records of pull request `pr`.
    OpenRecords { pr: u64, task: String, records: usize },
    /// Alondra recorded no update of pull request `pr`'s branch with its base.
    NoBranchUpdate { pr: u64 },
    /// Each start-problem decision pass reads at most this many times the card population.
    StartProblemReads { max_passes: u64 },
    /// Building the committed read index scans card history at most this many times.
    ReadIndexCards { max_passes: u64 },
    /// Task list and detail rendering reads at most this many cards from domain history.
    TaskPresentationReads { max_reads: u64 },
    /// Every transcript of the case was played to its end: the daemon sent what each expected and
    /// received everything it said.
    TranscriptsPlayed,
    /// The `host`-th host the daemon started for the case's provider (from 1) was handed the task's
    /// context in its bootstrap, holding `holds`.
    HandedOff { host: usize, holds: String },
    /// The pushes sent since the last checkpoint (the checkpoint sets `pushes`) include none, or
    /// none of that `delivery` (`alert`, `background` or `badge`).
    NoPushes { #[serde(default)] delivery: Option<String> },
    /// The last icon badge pushed since the last checkpoint (the checkpoint sets `pushes`) is `count`.
    Badge { count: u64 },
    /// The user's inbox (the home's «Waiting for You») holds no card.
    NoUserCard,
    /// No card whose id starts with `prefix` was ever opened, not even one withdrawn since:
    /// `host-lost` is the card that tells the user a session could not be resumed.
    NoCardOpened { prefix: String },
    /// The orchestrator has a case open (or, with `open = false`, none) to settle how the stopped
    /// node of `task` goes on: a card only it reads.
    StallCase { task: String, #[serde(default = "Expect::shown")] open: bool },
    /// The view `screen` as the iOS app reads it in English shows (or, with `present = false`, does
    /// not show) this text.
    ViewShows { screen: String, text: String, #[serde(default = "Expect::shown")] present: bool },
    /// What the daemon answered the permission `request` of the node of `task`: `allow`, `deny`,
    /// or `none` while it waits on the user's card.
    Answered { task: String, request: String, answer: String },
    /// The folder of the worktree of `task` is gone from disk.
    WorktreeRemoved { task: String },
    /// The worktree `name` no task recorded is still on disk, and the home lists it for
    /// `alondra doctor`.
    UnrecordedWorktreeKept { name: String },
    /// The file `path` of the worktree of `task` holds `text`, or, without `text`, does not exist.
    WorktreeFile { task: String, path: String, #[serde(default)] text: Option<String>, #[serde(default)] png: Option<[u32; 2]> },
    /// The worktree of `task` has the local branch `branch` checked out. With `at`, that branch is
    /// at the commit the ref `at` names in the worktree's repository.
    WorktreeBranch { task: String, branch: String, #[serde(default)] at: Option<String> },
    /// The orchestrator started `count` batches since the case started.
    OrchestratorStarts { count: usize },
    /// How many SDK hosts the daemon started for `task`, how many of them run now, and how many
    /// Claude sessions they held between them. Without `started`, any number of starts holds.
    /// With `last_account`, the last host started for `task` ran on that account.
    Hosts { task: String, #[serde(default)] started: Option<usize>, running: usize, sessions: usize, #[serde(default)] last_account: Option<String> },
    /// The first request of the last host started for `task` wrote at most `max` tokens to the
    /// prompt cache.
    CacheWritten { task: String, max: u64 },
    /// PR `pr`'s branch on the remote and the worktree of `task` are at the same commit: with
    /// `moved`, a commit other than the one the node last pushed, which holds the remote's `main`;
    /// without, that one.
    PrHead { pr: u64, task: String, moved: bool },
    /// The user has no open card about `task`: none of the task, none about one of its PRs.
    NoCards { task: String },
    /// Claude took `times` prompts that hold `text`: what Alondra told the nodes, as they read it.
    NodeTold { text: String, times: usize },
}

impl Expect {
    fn shown() -> bool {
        true
    }
}

pub fn parse_duration(text: &str) -> Result<Duration, ScenarioError> {
    let invalid = || ScenarioError::Invalid(format!("`{text}` is not a duration like 30s, 5m or 4h"));
    let split = text.find(|c: char| !c.is_ascii_digit()).ok_or_else(invalid)?;
    let amount: u64 = text[..split].parse().map_err(|_| invalid())?;
    match &text[split..] {
        "ms" => Ok(Duration::from_millis(amount)),
        "s" => Ok(Duration::from_secs(amount)),
        "m" => Ok(Duration::from_secs(amount * 60)),
        "h" => Ok(Duration::from_secs(amount * 3600)),
        _ => Err(invalid()),
    }
}

impl Scenario {
    pub fn parse(text: &str) -> Result<Self, ScenarioError> {
        let scenario: Scenario = toml::from_str(text).map_err(|error| ScenarioError::Invalid(error.to_string()))?;
        parse_duration(&scenario.max_virtual)?;
        for step in &scenario.steps {
            match step {
                Step::Advance { by } | Step::WeeklyLimit { resets_in: by, .. } => drop(parse_duration(by)?),
                Step::Github(GithubChange::RateLimit { lasts } | GithubChange::HoldGraphql { lasts }) => drop(parse_duration(lasts)?),
                Step::Rest { max } => drop(parse_duration(max)?),
                _ => {}
            }
        }
        Ok(scenario)
    }
}
