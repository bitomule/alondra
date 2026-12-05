# Account usage readouts

How Alondra words and draws the room left on your accounts.

## What the header says
<!-- section: account-usage.header-overview explains: account-usage.header, decision:the-usage-header-names-a-stopped-account -->

The header holds one reading for all accounts and says the most serious thing. First, a provider whose new work has to wait, in red. Next, an account that is stopped, because it reached a limit or is signed out, while the same provider can still work: the header names it, in yellow, and counts any other stopped ones. After that come a provider running low and one over today's pace, each judged by its best account, and last, room. Accounts that are disabled or paid per use are never named. A provider that was never measured is not said to have room.

## What each account's row says
<!-- section: account-usage.account-row-overview explains: account-usage.account-row, decision:one-word-per-account-state -->

Each account has a dot, a bar of what is left of its week, a word for its state and the figures behind it. A row at its limit says whether the weekly or the 5-hour limit stopped it, and when it comes back. A spent share of today reads as what was spent and what was due. Where there is no figure the bar is empty and grey, in the terminal and on the Mac. The dot is grey too when the account has no state to show: disabled, paid per use, not checked or never measured.

## When a task could not use the provider it asked for
<!-- section: account-usage.unavailable-provider-overview explains: account-usage.unavailable-provider, decision:unavailable-provider-is-recorded -->

A task that runs elsewhere because no account of the provider it asked for could take it says why with the words of the usage screen, read from that provider's accounts as they are now. It is the same for Codex, Claude and Antigravity. Only an account at its limit gets a return time. If the provider can work again by the time you read it, the sentence says only that it was not available for this task. Which provider could not take the task is recorded when its account is chosen; a task stored before that still says why, because the two sentences the daemon used to write are recognised for it.

## The quota of an account
<!-- section: account-usage.quota-line-overview explains: account-usage.quota-line, decision:a-screen-treats-every-provider-alike -->

In the Accounts list and in the account choice of a new task, every account says its quota the same way: a figure for each window it measures, when it resets and, if the reading is more than five minutes old, how old it is. An account never measured says «Cuota desconocida». The windows differ by provider because providers measure different things; whether the quota is shown does not.

## What the readouts reach
<!-- section: account-usage.boundary-overview explains: account-usage.boundary -->

These readouts only word and draw what Alondra already measured. Which account runs a task, when work waits and which cards are raised are decided elsewhere.
