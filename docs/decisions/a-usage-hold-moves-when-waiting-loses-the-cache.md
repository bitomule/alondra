+++
id = "a-usage-hold-moves-when-waiting-loses-the-cache"
title = "A task held by a usage limit goes on in the same conversation on another account when waiting would lose its prompt cache anyway"
status = "accepted"
date = "2026-12-03"
supersedes = ["a-usage-hold-waits-for-a-reading"]
superseded_by = ""
+++

## Context

A task held by its account's usage limit waited on that account until the limit reset, a reading of that account showed room, or the user pressed Try now. Room on another account never moved it. On 2026-12-03 six tasks waited hours for a weekly limit that reset three days later, while another Claude account of the same Mac had room and only one task worked. Moving each one by hand started a new conversation from a summary of the task's records.

The Claude adapter declares that its sessions go on under another of its accounts, and the selection policy already has a transition that restarts the execution and resumes its native session. Two Claude accounts whose folders read the same conversations can resume each other's sessions. A prompt cache belongs to one account: the first request of a conversation resumed on another account reads nothing from the cache. Alondra asks Claude to keep a conversation's cache for one hour after its last request, records when that request was and how long its cache lasts, and knows when each account's limit resets.

## Decision

A usage hold of a task still ends on an event, never on a retry clock: the reset time the provider gave passes; a usage reading of its account, measured after the latest refusal, shows room; or the user presses Try now. Of the tasks one account holds, the oldest goes on first and the rest follow when the provider answers it.

A held task also goes on, by itself, on another account of the same provider when all of these hold:

- the user turned on "Move a node when its account runs out" in Settings, which is off unless they turn it on and warns that Anthropic doesn't say whether switching accounts at the limit is allowed;
- the user pinned neither the task's account nor a model the other account does not offer;
- the other account has room, and the user's distribution between accounts chooses it among the accounts with room;
- the provider's adapter resumes its sessions under another account, and both accounts read the same conversations;
- its prompt cache would be gone when its account's limit resets: the cache expires (the time of its last request plus the time the cache lasts) at or before the reset. A cache that already expired, an unknown last request and an unknown reset time all count as gone.

It goes on in the same native conversation: the execution on its account stops, and one on the other account resumes that session, with no summary and no new conversation. If the cache would still be alive at the reset, the task waits on its own account, because waiting keeps the cache and the reset arrives first. A task that cannot resume its conversation on another account waits too: nothing starts it again from a summary by itself.

The same holds for a task the user resumed while its account is out of usage. What makes Alondra look again is an event (a refusal, a usage reading of any account, the user resuming a task), never a clock.

## Consequences

With that option on, a Mac with several accounts of one provider keeps working while one of them is at a weekly limit, without the user moving tasks by hand and without losing the conversation of any of them. The first request on the other account rewrites the cache, which costs no more than resuming the conversation after its cache expired on its own account. Only providers whose adapter declares resuming on another account move by themselves; the others keep waiting for their account. A move the user asks for keeps its own rules and does not depend on the option.

## Confirmation

The scenarios of `usage-hold.move-to-another-account` start a held task on another account with the same native session when the cache expires before the reset, and keep it waiting when the cache outlives the wait or the option is off, with a virtual clock. The scenarios of `usage-hold.resume-on-margin` still count the hosts started while a limit stands.
