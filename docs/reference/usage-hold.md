# The usage hold

How a task that its account's usage limit holds waits and goes on, for every provider with a
usage meter (Claude, Codex, Antigravity). The specs under `specs/usage-hold/` are the source of
truth; where this page disagrees with one, the spec wins.

## When a held task goes on
<!-- section: usage-hold.resume-on-margin-overview explains: usage-hold.resume-on-margin, decision:a-usage-hold-waits-for-a-reading -->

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

Room on another account, of the same provider or of another one, leaves the held task where it
is: new work starts on that account, and the held task waits for its own. Moving a started task to
another account is out of this change, and so are nodes started with `claude --bg`, which keep
their own wait.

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
room on any account lets new work start; a task already held keeps waiting for its own account.
With no signed-in account at all (signed out, turned off or pay per use) the texts still say to
check Accounts, and a known reset time is still shown as the hour the limit ends.

## The card of a provider hold
<!-- section: usage-hold.hold-card-overview explains: usage-hold.hold-card, decision:a-screen-treats-every-provider-alike -->

When tasks wait because their provider's session ended, its service fails or its usage limit is reached, the card says it in one wording for every provider and only the name changes. It counts the tasks that wait on the same hold, names the account when the Mac has more than one of that provider, and for a failing service quotes what the provider said.

## A change of role while the account is at its limit
<!-- section: usage-hold.role-change-overview explains: usage-hold.role-change, decision:a-usage-hold-waits-for-a-reading -->

When the user approves the plan of a task in stages, the next agent needs an account with room. If the only account that can serve it has just reached its 5-hour limit, and it said when it resets, the task waits for that account: its host may close meanwhile, and that is no problem for the user, so no card is raised. The change of role starts by itself once the reset passes. Alondra uses no clock of its own for this; the reset time the account announced is the event that sends the task on.
