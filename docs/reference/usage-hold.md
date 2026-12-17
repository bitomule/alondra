# The usage hold

How a task that its account's usage limit holds waits and goes on, for every provider with a
usage meter (Claude, Codex, Antigravity). The specs under `specs/usage-hold/` are the source of
truth; where this page disagrees with one, the spec wins.

## When a held task goes on
<!-- section: usage-hold.resume-on-margin-overview explains: usage-hold.resume-on-margin, decision:a-usage-hold-moves-when-waiting-loses-the-cache -->

When a provider refuses a task for its account's usage limit, the task waits on that account and
nothing sends it back on a clock. It goes on on one of three events: the reset time the provider
gave passes; a usage reading of the same account, measured after the latest refusal, shows room;
or the user presses Try now. A reading taken before the refusal says nothing about the limit that
followed it, so it is ignored, and when the provider refuses the task again only a newer reading
counts.

The usage meter already reads every account without starting a task: Claude's native usage,
Codex's rate limits and Antigravity's `agy /usage`, when the daemon starts, on their own schedule,
on a new sign-in and on every reading a running task receives. That reading is the event. Room is
what the meter of that provider reports: for Antigravity, a group of models with room again. Of
the tasks one account holds, the oldest goes on first: if the provider answers it, the rest
follow; if it refuses again, the rest keep waiting without starting a host.

Room on an account of another provider leaves the held task where it is: new work starts there,
and the held task waits for its own account. Room on another account of the same provider moves it
only when the user turned on moving a node and waiting would lose its prompt cache anyway, as the
next section says. Nodes started with `claude --bg` keep their own wait.

## When a held task goes on on another account
<!-- section: usage-hold.move-to-another-account-overview explains: usage-hold.move-to-another-account, decision:a-usage-hold-moves-when-waiting-loses-the-cache -->

A task held by its account's usage limit, or resumed by the user while its account is out of
usage, goes on by itself on another account of the same provider that has room, when the user
turned on «Mover un nodo cuando su cuenta se agota» ("Move a node when its account runs out") in
Settings › Accounts. That option is off unless the user turns it on, and the row says that
Anthropic doesn't say whether switching accounts at the limit is allowed; while it is off the task
waits for its own account. Moving a task by hand (`alondra move`) does not depend on it. It keeps
its conversation: the execution on its account stops and one on the other account resumes the same
native session, with no summary and no new conversation. That needs the provider's adapter to
resume sessions under another account and both accounts to read the same conversations; without
either, the task waits for its own account.

It moves only when waiting would lose its prompt cache anyway. Alondra asks Claude to keep a
conversation's cache for one hour after its last request, and the cache belongs to one account, so
the first request on another account reads nothing from it. If the cache expires at or before the
moment its account's limit resets, the task moves. If the cache would still be alive at the reset,
the task waits: the reset comes first and the conversation goes on with its cache. A cache that
already expired, an unknown last request and an unknown reset time count as gone, so a weekly limit
that resets days later always lets the task move.

The account the user pinned, or a pinned model the other account does not offer, keeps the task
where it is. Among the accounts with room, the user's distribution between accounts chooses. With
no other account with room, the task waits, and a usage reading that shows room on one is the event
that moves it. A daemon that stops in the middle of the move finishes it after the restart, and the
task starts once on the other account.

## What a held task says
<!-- section: usage-hold.held-state-overview explains: usage-hold.held-state -->

The state names the provider, and the account when the Mac has more than one account of that
provider. While the reset time the provider gave is ahead, the state shows it: «Límite de Codex
hasta las 12:00». Without one, or once it passed and the limit still stands, the state says what
lets it go on: «Límite de Claude (Trabajo) · sigue cuando la cuenta tenga margen». The card of the
hold says the same, names the provider, and no longer promises a retry.

## When no account has room
<!-- section: usage-hold.no-account-has-room-overview explains: usage-hold.no-account-has-room -->

When at least one signed-in subscription account is out of usage, no account can work and no
reset time is known, the rest of the app says so instead of sending the user to Accounts: the
status header reads «Sin margen de uso · sigue cuando una cuenta tenga margen», a queued task that
has not started reads «Sin margen de uso · arranca cuando una cuenta tenga margen», and the notice
to the phone reads «Sin margen de uso: sigue cuando una cuenta tenga margen». A usage reading with
room on any account lets new work start; a task already held goes on with an account of its
provider that has room, in its own conversation, when the user turned on moving a node and waiting
would lose its prompt cache (as "When a held task goes on on another account" says), and otherwise
keeps waiting for its own account. With no signed-in account at all (signed out, turned off or pay
per use) the texts still say to check Accounts, and a known reset time is still shown as the hour
the limit ends.

## The card of a provider hold
<!-- section: usage-hold.hold-card-overview explains: usage-hold.hold-card, decision:a-screen-treats-every-provider-alike -->

When tasks wait because their provider's session ended, its service fails or its usage limit is reached, the card says it in one wording for every provider and only the name changes. It counts the tasks that wait on the same hold, names the account when the Mac has more than one of that provider, and for a failing service quotes what the provider said.

## A change of role while the account is at its limit
<!-- section: usage-hold.role-change-overview explains: usage-hold.role-change, decision:a-usage-hold-moves-when-waiting-loses-the-cache -->

When the user approves the plan of a task in stages, the next agent needs an account with room. If the only account that can serve it has just reached its 5-hour limit, and it said when it resets, the task waits for that account: its host may close meanwhile, and that is no problem for the user, so no card is raised. The change of role starts by itself once the reset passes. Alondra uses no clock of its own for this; the reset time the account announced is the event that sends the task on.

## A signed-out account keeps its work
<!-- section: usage-hold.signed-out-account-keeps-its-work-overview explains: usage-hold.signed-out-account-keeps-its-work, decision:a-signed-out-account-keeps-its-work -->

When an account's sign-in expires, Alondra does not send its work to another account. Signing in again is a quick fix the user makes, and the account keeps the prompt cache of its conversations, so moving everything at once to another account would lose every cache and spend that account in minutes. A task whose conversation runs on the signed-out account, the orchestrator, and any new start that the distribution between accounts gives to that account wait for its sign-in, and the header asks the user to sign in. New work the distribution gives to another account with room still starts there. The distribution counts the signed-out account by its last usage reading: one Alondra never measured, or whose reading shows its session or week used up, holds no work. When the account check or an answer from Claude sees the account signed in again, the waiting work starts on it.

## A cancelled task's move ends with it
<!-- section: usage-hold.cancelled-move-overview explains: usage-hold.cancelled-move -->

A task can be cancelled while it moves to another account, even after the move admitted the node
that was to go on there. The next time Alondra looks at the changes under way, that move ends as
aborted: no host starts for the task and none is taken over, and the move is not looked at again.
A move an older version left under way for a task that was already cancelled ends the same way
once Alondra starts. A takeover asked for a task that already ended does nothing: an ended task
has no host to take over, so nothing is reserved, recorded or retried. Before this, a cancelled
task whose move had admitted its node was taken over again every few seconds, each failure
recording a lost host whose own change woke the next attempt.
