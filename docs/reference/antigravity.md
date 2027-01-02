# Antigravity

How Alondra runs nodes on Antigravity accounts, in plain words. The specs under
`specs/antigravity/` are the source of truth; where this page disagrees with one, the spec wins.
The specs state what Alondra does today. Where a decision fixes a behaviour that is not built yet,
this page says so and names the decision; its scenarios arrive with the change that builds it.

## What the integration is
<!-- section: antigravity.overview explains: antigravity.boundary, boundary:antigravity, decision:antigravity-reaches-google-through-agy -->

Antigravity is Google's coding agent. Its command-line program, `agy`, speaks the Agent Client
Protocol (ACP) on standard input and output. Alondra runs a node on an Antigravity account by
starting an Antigravity host, a process of its own that starts `agy acp` and translates between ACP
and the host protocol every Alondra host speaks. The orchestrator never runs on Antigravity.

Alondra learns everything about an Antigravity account from `agy` itself: its version, its ACP
server and its `/usage` report. It never calls Google's internal endpoints, because a client that
does can get the account flagged. Today Alondra makes no call to Google of its own. The only
network call of the integration stays on the Mac: the Antigravity host of a node, and the hook `agy`
runs for it in an account folder Alondra keeps, send what the node changed to the Alondra daemon at
`/agents/edit-notice` on 127.0.0.1, for the change notice. The decision
`antigravity-reaches-google-through-agy` allows a call to Google, not built yet: to its public Gemini
API, to check a Gemini API key when it is saved and once a day.

## Accounts, access and the key
<!-- section: antigravity.accounts-and-keys explains: antigravity-accounts.accounts, antigravity-keys.key-file, antigravity-keys.key, decision:antigravity-key-in-a-private-file, decision:antigravity-key-change-reaches-running-nodes -->

An Antigravity account reaches Google in one of four ways, its access: `google` (agy's own Google
sign-in), `enterprise` (a Gemini Enterprise sign-in with a project and a location), `api_key` (a
Gemini API key) or `cloud_project` (a Google Cloud project, with an Agent Platform key or the Mac's
application default credentials). The default account is agy's own sign-in in `~/.gemini`. Every
other account is named and gets a private folder,
`<Alondra home>/provider-accounts/antigravity/<account>/`, which links the user's own rules, skills
and settings from `~/.gemini` but keeps its own sign-in. Alondra never signs in for the user: the
accounts screen shows the command that does.

A key account keeps its key in the file `gemini-api-key` of its folder. Alondra writes it whole,
private to the user, never through a link. The daemon and the host read it by one rule that both
test against, so a file is the same key, or no key, wherever it is read. The key reaches only that
account's `agy`, through its environment, and appears nowhere else: not in `options.toml`, the
domain, a view, a reply, a receipt or a log. Changing an account's access away from one that takes
a key removes the key, and removing the account removes its folder.

A removed key starts no later `agy`. `agy` reads its key only when it starts, so once the user
saves another key each running turn ends on the old one and the node's next input goes to a new
host, with the new key, in the same session. The decision
`antigravity-key-change-reaches-running-nodes` goes further, and is not built yet: removing a key
will stop the nodes running on the account at once.

## Checking an account, its models and its usage
<!-- section: antigravity.checks explains: antigravity-accounts.account-check, antigravity-sessions.models, antigravity-usage.usage, antigravity-usage.quota, decision:antigravity-quota-holds-its-group, decision:antigravity-refused-key-signs-the-account-out, decision:antigravity-one-version-rule -->

The account check runs `agy --version` and then `agy acp` without a prompt: it initializes, signs
in with the account's key when the access takes one, opens a session to read the models and
thinking levels it offers, and closes it. It never starts a Google sign-in. An account checks
signed in, signed out, or unavailable with a reason (agy is missing, too old, or another agent). A
signed-in result stands for a day and any other result for an hour; changing the account, its key
or the `agy` on the Mac checks it again at once. The lowest version Alondra runs is `1.5.12`. The
check and the host read a version by one rule, its numbers, so that `1.5.14-beta` counts as
`1.5.14` for both, and accept the same names (decision `antigravity-one-version-rule`).

A key Google refuses during a turn signs its account out and holds the task on the sign-in card,
which asks for another key (decision `antigravity-refused-key-signs-the-account-out`). The host
decides it on Google's error in the session's log, never on the turn's text, and only for an account
that keeps a key: a reason that starts with `API_KEY_`, such as `API_KEY_INVALID`, a 401 or a 403. `agy` accepts any key, so
the daily check does not sign the account in again with the same one: another saved key or the
user's "I signed in" does. Checking a key against Google's public Gemini API when it is saved and
once a day, which the same decision asks for, is not built yet.

A Google-signed-in account reads its usage with `agy -p /usage` after its check, and again in the
account round every ten minutes when a node finished a turn on it since its last reading; an
account no node ran on keeps only the reading of its check. Each quota pool becomes one window, with
the models it covers. The
account stops taking tasks only when every pool ran out, and comes back at the soonest reset.
Accounts billed per use read no usage. A task that asks for a thinking level its model does not
offer is refused before any host starts, saying which level the model does not offer.

`agy` says a quota ran out only as the text of a turn that ends `end_turn`, but such a turn carries
no usage of the model. After a turn without usage, the host reads the steps that turn added to the
log `agy` keeps of the session on disk, read only, and never calls Google. When it
holds Google's error with the reason `QUOTA_EXHAUSTED`, the turn ends as a rate limit with its
`quotaResetTimeStamp` (decision `antigravity-quota-holds-its-group`). The task then waits for the
pool that lists its model: until its reset, or, when the error names none, until a usage reading
shows room in that pool or says when it resets, and goes on by itself with the same input. The
account keeps taking tasks whose models draw on another pool, and a turn answered on one pool frees
only the tasks that wait for it. A task whose model no pool lists, and any task on a reading stored
before readings kept their models, waits as if the account had one pool. A Gemini Enterprise
account, which has no usage reading, takes no new node until the reset.

A turn without usage whose log names neither a used-up quota nor a refused key ends as a rate limit
with no reset. An account with no usage reading (Gemini Enterprise and those billed per use) tries
its task again 30 minutes later; a Google-signed-in one waits for its next reading.

## A node's session
<!-- section: antigravity-sessions.sessions explains: antigravity-host.host-opening, antigravity-sessions.sessions, antigravity-permissions.permissions, antigravity-sandbox.sandbox, antigravity-turns.turns, decision:antigravity-forgotten-session-goes-on-from-files, decision:antigravity-blocked-tools-hold-the-account, decision:antigravity-nodes-run-in-agys-sandbox -->

The host checks the `agy` it started before it offers any input, builds agy's environment from the
account alone (inherited Google credentials are always removed), gives agy Alondra's MCP server so
the node can deliver, and passes the node's instructions with the session when agy accepts them
there, or ahead of the first prompt otherwise. It then applies the node's model and thinking level.
Anything that keeps the session from opening refuses the input as never offered, with a code that
says why.

The host remembers which ACP session it opened, in a private file, and a later host of the same
node resumes it, so the conversation goes on where it was. When `agy` no longer holds that session,
after the node's host died or after a new daemon took the host over, the new session's first prompt
holds the node's instructions, the task's handoff and the next input, in that order. As after a
reset, the handoff names the file of the task's records (and of its approved plan) in the task's
folder of Alondra's files instead of carrying them, so it fits the host's 256 KiB of startup data
however long the task's history is (decision `antigravity-forgotten-session-goes-on-from-files`). The host sends one prompt at
a time; an input offered during a turn waits for the turn to end. A prompt `agy` ends without a
stop reason Alondra can read fails its turn and leaves the node idle; a `tool_call_update` `agy`
sends after its prompt ended opens no turn of its own. Stopping a node by force ends `agy` and every
process of the host's process group, which `agy` and what it starts share.

A node's `agy` always runs in its own sandbox (`agy acp --sandbox`). The host never passes
`--dangerously-skip-permissions`: on a real `agy` it lets a command the model marks `BypassSandbox`
run outside the sandbox without asking anyone (decision `antigravity-nodes-run-in-agys-sandbox`).
Alondra's default mode and `dontAsk` put `agy` in its `accept-edits` mode, and plan mode in its
`plan` mode. With an account whose organization forces the sandbox, a sandboxed command can write
only `/tmp`, so any command that writes the worktree leaves the sandbox.

Before anything else, in every mode, the host refuses what a node may never do, with the same
rules and the same list of cases as the Claude and Codex hosts: it answers "reject once", or
"cancelled" when `agy` offers no such option, and puts no card in front of the user. It checks a
command as a shell command, and the path of a call that reads or writes a file as that file; a
check that fails lets the request go on as before. The veto sees only what `agy` asks about: a
call `agy` runs without asking, and a file read outside `strict` permissions, never reaches it
([settings](https://antigravity.google/docs/settings/)). An ACP permission answer carries no
reason, so `agy` learns only that the call was rejected, never why.

Then the host answers by itself what the sandbox already confines: a
`run_command` whose `BypassSandbox` argument is `false`, a file tool whose every location is inside
the working folder, and a call to one of Alondra's own tools, which `agy` makes through its tool
`call_mcp_tool` naming the server `alondra`. It decides on those typed arguments, never on a
command's text. Anything else leaves the sandbox: in the default mode it becomes a permission for
the user, titled with `agy`'s tool and the summary it gives ("run_command: Open the pull request")
and showing the command or the file, never the request's JSON; in `dontAsk` it is denied without a
card. A command's card offers "allow once", "allow in this task" and "deny"; "allow in this task"
follows the rule Claude nodes already follow: the same command asked again in the same task is
answered by Alondra without a card, a different one such as another `git commit` message or a
`git push` asks again, and nothing is ever written into `agy`'s settings.
In plan mode every request is asked, Alondra's own tools included. The host answers with exactly
one of `agy`'s own options, never an "always" one: "allow once" or "reject once" for a permission,
the chosen option for a question `agy` asks with options of its own. A question the user denies,
and any request an interrupt ends, is answered "cancelled". A request too large to keep on a card
is answered by the host ("reject once", or "cancelled" when it has no such option) and reported,
and the session goes on. The host keeps the answers of the current turn only, so a long session can
ask as many decisions as it needs.

An organization can keep `agy` from starting Alondra's own tools, and a node without them could
never deliver (decision `antigravity-blocked-tools-hold-the-account`). Alondra's MCP server tells the
daemon when `agy` starts it, and the daemon keeps that notice with the execution, through its own
restarts. A turn that ends as usual without it stops the task on a card and the account takes no
more nodes; an interrupted or failed turn, or one on a host an earlier Alondra started, tells
nothing. The card offers to try again, with a new `agy` in the same session, or to move the task to
another account that can take it. The account takes nodes again once its tools start, or once the
user turns it off and on or changes its access; a move leaves it without nodes. Tools that start
late take the card away and the task goes on by itself.

The task's list follows the steps `agy` keeps with its `update_steps` tool, and the node's activity
names `agy`'s tool with the summary `agy` gives for it.

A signed-out account holds its task on the card "Sign in to Antigravity outside Alondra" and starts
no other host until the user signs in and tries again.

## What is measured and what is assumed
<!-- section: antigravity.measured explains: antigravity.conformance -->

The conformance transcripts and the fake `agy` the tests run are written by hand; beside them, the
recordings of real `agy` sessions (with synthetic paths and ids) are played as they were. These facts about
a real `agy` were measured: the text of a turn arrives as `agent_message_chunk` updates; upstream
errors from Google, including a refused key, arrive as that text, in a turn that ends with
`end_turn`, not as an error; `authenticate` with `gemini-api-key` accepts
any key, and refuses with -32602 when no key reaches it; `authenticate` with `agent-platform`
refuses at once with -32602 when `GOOGLE_CLOUD_PROJECT` is missing, a quota project or a key not
being enough, and with -32603 when no Application Default Credentials are found, even with a key;
`session/new` of an account that is not signed in is refused with -32000; `session/resume` keeps
the conversation across processes, is answered with the session's models, modes and config
options, as `session/new` is, and is refused with -32603 for a session `agy` does not hold; the
`_meta` system prompt append reaches the model; `usage_update` reports the context used; a
thinking level is kept across a change of model when the new model offers it; a change of model or thinking level `agy` offers is answered with the session's config options, and `session/close` with an empty result (measured on 1.5.27); each model is listed once per thinking level; the session modes
are `default`, `accept-edits` and `plan` (still on 1.6.1, with no `auto`), and `session/set_mode` for one of them is accepted; `agy` ends when its input closes; measured on
1.5.32 and 1.6.1: a permission is asked with `session/request_permission`, string ids, the tool
call and the options "Allow" (`allow_once`, id `allow`) and "Deny" (`reject_once`, id `deny`), and
the turn goes on once it is answered; a tool call carries `name`, `args` (the same as `rawInput`,
with Go-style names such as `CommandLine`, `BypassSandbox`, `toolSummary`, `Path`, `Content`),
`kind`, `title` (the command line for `run_command`, "File <path>" for a file tool, "MCP Tool
<tool>" for `call_mcp_tool`) and `locations`; a tool call is first reported `in_progress`, then
`pending` while its permission is asked, then `in_progress` and `completed` or `failed`; a command's
output and exit code come in `rawOutput`, and a refused call's `rawOutput` is text; Alondra's tools
are called through `call_mcp_tool`, a tool call of kind `execute`, with `ServerName`, `ToolName` and
`Arguments`; the steps of a
turn are kept with the tool `update_steps`; `usage_update` carries `_meta.antigravity.turnUsage`
after each model call and a prompt whose model answered carries `usage`; a used-up quota answers
with a message, `end_turn` and no usage, and the session's log on disk holds Google's
`google.rpc.ErrorInfo` with `QUOTA_EXHAUSTED` and `quotaResetTimeStamp`; `--sandbox` makes a
command's write outside the workspace fail, `--dangerously-skip-permissions` runs a command marked
`BypassSandbox` with no request, and with an organization that forces the sandbox a sandboxed
command writes only `/tmp`; and `initialize`
answers as `agy` 1.5.17 did: protocol 1; loading, resuming, closing and listing sessions, and extra
folders; images and embedded context in prompts; signing out; Antigravity's tier and system prompt
append under `_meta`; the name `Antigravity ACP Server` with its version in `agentInfo.version`;
and the sign-in methods `oauth-personal`, `oauth-business`, `gemini-api-key` and `agent-platform`.
These are still assumptions that the fake encodes: `agy` starts the MCP servers of its session as the
session opens, before its first turn ends, which its
[documentation](https://antigravity.google/docs/mcp/) does not say; an MCP server the organization
does not allow is accepted in `session/new`, never started and reported nowhere; a refused key is
kept in the session's log as a used-up quota is, with the code, status and reason the
[Gemini API](https://ai.google.dev/gemini-api/docs/troubleshooting) and
[Google Cloud](https://cloud.google.com/apis/design/errors) document; `session/set_mode` refused with -32602 for a mode
`agy` does not offer; the same request asked again with the same id; a command that stays inside
`agy`'s sandbox (`BypassSandbox` false) run without asking and reported `in_progress`, then
`completed` with its output and exit code; a call that reads or edits a
file asked with its path under `Path` for `read_file` and `edit_file`, the names the
[hooks documentation](https://antigravity.google/docs/hooks/) gives, and under `AbsolutePath` and
`TargetFile` for the retired `view_file` and `write_to_file`; a prompt ended `cancelled` once `agy` receives
`session/cancel`; a `usage_update` before an answer that does not end with `end_turn`, as before an
`end_turn` one; the answer to `session/prompt` carrying the tokens spent in `usage`, as
`inputTokens`, `outputTokens`, `cachedReadTokens` and `totalTokens`; errors with structured `data`, and the exact shape of a used-up quota;
`agent-platform` refused with -32602 when `GOOGLE_CLOUD_LOCATION` is missing (only its error text
says so) and accepted once Application Default Credentials are found, without a browser; a resume
of an account that is not signed in refused with -32000; a model or thinking level `agy` does not
offer refused with -32602; the thinking level falling back to `medium` when a new model does not
offer it; a model offering a thinking level `extra`; a step's reasoning reported as
`agent_thought_chunk` updates before its answer; and a process `agy` starts staying in its
process group. The host never signs in with a browser method, loads or lists a session, so the
fake does none of these.

The fake lists every behaviour it has with one class: `measured`, with the sentence above or the
recording it comes from; `assumed`, with its claim; or `fault`. It names the behaviour each time it does
it, and refuses to start when one is not in the list or has not exactly one class. It records each
assumption it makes; a spec that rests on one says "when agy …", and each test names, with
`// assumption:` comments, exactly the claims the fake recorded for it.

The assumptions are what the fake says `agy` does. Apart from them, a test may turn on a fault to
exercise Alondra's own defences, whatever a real `agy` does: `agy` ignoring SIGTERM and staying
alive after its input closes; `agy` never answering `session/cancel`; `agy` never replying to a
method; `agy` exiting in the middle of a method; a process `agy` started ignoring SIGTERM; a
folder of `agy`'s TMPDIR the host cannot empty; and an `initialize` answer that does not advertise
resuming, closing a session or appending to the system prompt, carries another protocol version or
no version Alondra can read, or comes from another agent. These are faults, neither measured facts nor assumptions about `agy`: the
fake makes each only when a test turns it on, ends when one happens with nothing turning it on, and
records it apart from the assumptions.
