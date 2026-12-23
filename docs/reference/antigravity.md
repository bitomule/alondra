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
does can get the account flagged. Today Alondra makes no network call of its own. The decision
`antigravity-reaches-google-through-agy` allows one, not built yet: to Google's public Gemini API,
to check a Gemini API key when it is saved and once a day.

## Accounts, access and the key
<!-- section: antigravity.accounts-and-keys explains: antigravity.accounts, antigravity.key-file, antigravity.key, decision:antigravity-key-in-a-private-file, decision:antigravity-key-change-reaches-running-nodes -->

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

A removed key starts no later `agy`. The decision `antigravity-key-change-reaches-running-nodes`
goes further, and is not built yet: removing a key will stop the nodes running on the account at
once, and replacing it will let each running turn end and give the next turn the new key.

## Checking an account, its models and its usage
<!-- section: antigravity.checks explains: antigravity.account-check, antigravity.models, antigravity.usage, decision:antigravity-quota-holds-its-group, decision:antigravity-refused-key-signs-the-account-out, decision:antigravity-one-version-rule -->

The account check runs `agy --version` and then `agy acp` without a prompt: it initializes, signs
in with the account's key when the access takes one, opens a session to read the models and
thinking levels it offers, and closes it. It never starts a Google sign-in. An account checks
signed in, signed out, or unavailable with a reason (agy is missing, too old, or another agent). A
signed-in result stands for a day and any other result for an hour; changing the account, its key
or the `agy` on the Mac checks it again at once. The lowest version Alondra runs is `1.5.12`. The
check and the host read a version by one rule, its numbers, so that `1.5.14-beta` counts as
`1.5.14` for both, and accept the same names (decision `antigravity-one-version-rule`).

The decision `antigravity-refused-key-signs-the-account-out`, not built yet, checks a Gemini API key
against Google's public Gemini API when it is saved and in the daily check: a key Google refuses
will sign the account out, and a key Google refuses during a turn will hold the task like a refused
sign-in.

A Google-signed-in account reads its usage with `agy -p /usage` after its check, and again in the
account round every ten minutes when a node finished a turn on it since its last reading; an
account no node ran on keeps only the reading of its check. Each quota pool becomes one window. The
account stops taking tasks only when every pool ran out, and comes back at the soonest reset.
Accounts billed per use read no usage. A task that asks for a thinking level its model does not
offer is refused before any host starts, saying which level the model does not offer. The decision `antigravity-quota-holds-its-group`, not
built yet, makes a turn that ends because its group's quota ran out wait for that group's reset and
then go on by itself, while the account keeps taking tasks whose models have room.

## A node's session
<!-- section: antigravity.sessions explains: antigravity.host-opening, antigravity.sessions, antigravity.permissions, antigravity.turns, decision:antigravity-forgotten-session-goes-on-from-files, decision:antigravity-blocked-tools-hold-the-account -->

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
folder of Alondra's files instead of carrying them, so it fits the host's 64 KiB of startup data
however long the task's history is (decision `antigravity-forgotten-session-goes-on-from-files`). The host sends one prompt at
a time; an input offered during a turn waits for the turn to end. A prompt `agy` ends without a
stop reason Alondra can read fails its turn and leaves the node idle; a `tool_call_update` `agy`
sends after its prompt ended opens no turn of its own. Stopping a node by force ends `agy` and every
process of the host's process group, which `agy` and what it starts share.

When `agy` asks a permission, the host turns it into a decision for the user, unless the session's
mode answers it by itself, and answers with exactly one of `agy`'s own options, never an "always"
one: "allow once" or "reject once" for a permission, the chosen option for a question `agy` asks
with options of its own. A question the user denies, and any request an interrupt ends, is answered
"cancelled". A call to one of Alondra's own tools is allowed without asking in every mode but plan,
whatever modes `agy` offers; in plan mode it asks like any other. Before any of that, in every mode,
the host refuses what a node may never do, with the same rules and the same list of cases as the
Claude and Codex hosts: it answers "reject once", or "cancelled" when `agy` offers no such option,
and puts no card in front of the user. It checks a command as a shell command, and the path of a
call that reads or writes a file as that file; a check that fails lets the request go on as before.
Two limits remain. The veto sees only what `agy` asks about: a call `agy` runs without asking, as
its `auto` mode or an allow rule lets it, and a file read outside `strict` permissions, never
reaches the host
([settings](https://antigravity.google/docs/settings/)). And an ACP permission answer carries no
reason, so `agy` learns only that the call was rejected, never why. A request too large to keep on a
card is answered by the host ("reject once", or "cancelled" when it has no such option) and
reported, and the session goes on. The host keeps the answers of the current turn only, so a long
session can ask as many decisions as it needs. The decision
`antigravity-blocked-tools-hold-the-account`, not built yet, holds the task of an account whose
`agy` does not start Alondra's tools on a card, and gives the account no more nodes, because its
nodes could not deliver.

A signed-out account holds its task on the card "Sign in to Antigravity outside Alondra" and starts
no other host until the user signs in and tries again.

## What is measured and what is assumed
<!-- section: antigravity.measured explains: antigravity.conformance -->

The conformance transcripts and the fake `agy` the tests run are written by hand. These facts about
a real `agy` were measured: upstream errors from Google, including a refused key, arrive as the text
of a turn that ends with `end_turn`, not as an error; `authenticate` with `gemini-api-key` accepts
any key, and refuses with -32602 when no key reaches it; `authenticate` with `agent-platform`
refuses at once with -32602 when `GOOGLE_CLOUD_PROJECT` is missing, a quota project or a key not
being enough, and with -32603 when no Application Default Credentials are found, even with a key;
`session/new` of an account that is not signed in is refused with -32000; `session/resume` keeps
the conversation across processes, is answered with the session's models, modes and config
options, as `session/new` is, and is refused with -32603 for a session `agy` does not hold; the
`_meta` system prompt append reaches the model; `usage_update` reports the context used; a
thinking level is kept across a change of model when the new model offers it; a change of model or thinking level `agy` offers is answered with the session's config options, and `session/close` with an empty result (measured on 1.5.27); each model is listed once per thinking level; the session modes
are `default`, `accept-edits` and `plan`; `agy` ends when its input closes; and `initialize`
answers as `agy` 1.5.17 did: protocol 1; loading, resuming, closing and listing sessions, and extra
folders; images and embedded context in prompts; signing out; Antigravity's tier and system prompt
append under `_meta`; the name `Antigravity ACP Server` with its version in `agentInfo.version`;
and the sign-in methods `oauth-personal`, `oauth-business`, `gemini-api-key` and `agent-platform`.
These are still assumptions that the fake encodes: an `auto` session mode, which 1.5.17 does not
offer; `session/set_mode` accepted for an offered mode and refused with -32602 for another; a
permission asked with `session/request_permission`, carrying the tool call and its options, the
turn going on once it is answered, and the same request asked again with the same id; a tool
call's `name` shaped `mcp_alondra_<tool>`, and its title that name; a permission asked for a call
that reads or writes a file with its path in `rawInput`, under `Path` for `read_file`, `write_file`
and `edit_file`, the names the [hooks documentation](https://antigravity.google/docs/hooks/) gives,
and under `AbsolutePath` and `TargetFile` for the retired `view_file` and `write_to_file`, the
path again in `args`, the `kind` `read` or `edit`, and a title made of the name and the path; a command's tool call named `run_command`, titled with
its command line and of `kind` `execute`, reported `pending`, then `in_progress`, then `completed`
with the output and exit code in `rawOutput`; a prompt ended `cancelled` once `agy` receives
`session/cancel`; a `usage_update` before an answer that does not end with `end_turn`, as before an
`end_turn` one; errors with structured `data`, and the exact shape of a used-up quota;
`agent-platform` refused with -32602 when `GOOGLE_CLOUD_LOCATION` is missing (only its error text
says so) and accepted once Application Default Credentials are found, without a browser; a resume
of an account that is not signed in refused with -32000; a model or thinking level `agy` does not
offer refused with -32602; the thinking level falling back to `medium` when a new model does not
offer it; a model offering a thinking level `extra`; a step's reasoning reported as
`agent_thought_chunk` updates before its answer; and a process `agy` starts staying in its
process group. The host never signs in with a browser method, loads or lists a session, so the
fake does none of these. The fake calls `assume` with each claim where it makes it, which records
the claim; a spec that rests on one says "when agy …", and each test names, with
`// assumption:` comments, exactly the claims the fake recorded for it.

The assumptions are what the fake says `agy` does. Apart from them, a test may turn on a fault to
exercise Alondra's own defences, whatever a real `agy` does: `agy` ignoring SIGTERM and staying
alive after its input closes; `agy` never answering `session/cancel`; `agy` never replying to a
method; `agy` exiting in the middle of a method; a process `agy` started ignoring SIGTERM; a
folder of `agy`'s TMPDIR the host cannot empty; and an `initialize` answer that does not advertise
resuming, closing a session or appending to the system prompt, carries another protocol version or
no version Alondra can read, or comes from another agent. These are faults, neither measured facts nor assumptions about `agy`: the
fake makes each only when a test turns it on, and calls `inject` with it where it makes it, which
records it apart from the assumptions.
