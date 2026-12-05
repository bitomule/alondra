+++
id = "a-usage-hold-waits-for-a-reading"
title = "A task held by a usage limit goes on on an event, never on a retry clock"
status = "superseded"
date = "2026-11-30"
supersedes = []
superseded_by = "a-usage-hold-moves-when-waiting-loses-the-cache"
+++

## Context

When a provider refused an SDK task for its account's usage limit and gave no reset time, the daemon sent the task back every 10 minutes while the limit stood. Each time a host started and the provider refused it again, costing a process and a refused request, and the task's state promised a retry that proved nothing. Claude, Codex and Antigravity all refuse a task for its account's usage limit, and the daemon already measures every account of each of them without starting a task: Claude's native usage, Codex's rate limits and Antigravity's `agy /usage`, at start, on a schedule of their own, on a new sign-in and on every reading a running task receives.

## Decision

A usage hold of a task waits for its own account, whatever its provider, and ends only on an event: the reset time the provider gave passes; a usage reading of that account, measured after the latest refusal, shows room; or the user presses Try now. There is no retry interval for usage holds. Of the tasks one account holds, the oldest goes on first and the rest follow when the provider answers it. Room on another account, of the same provider or of another one, does not move a held task. One component, `usage-hold`, decides this for every provider with a usage meter; what counts as room is what the meter of that provider reports. The usage meters keep their own pace; they are the source of the event, not part of this decision. Nodes started with `claude --bg` keep their own wait.

## Consequences

While a limit stands no host starts for a held task, on any provider. A task goes on at most one meter interval after its account has room, unless a running task of that account reports a reading sooner. A meter reading that says room too early costs one refused start of the oldest task, never one per held task. A provider added later with a usage meter gets the same hold without a code path of its own. Holds stored by earlier versions read as before: the refusal time is the time their card was raised.

## Confirmation

The scenarios of `usage-hold.resume-on-margin` count the hosts started while a limit stands and after a reading with room, for Claude, Codex and Antigravity accounts, and the usage-limit cases of the scenario harness show no host started between the refusal and the first reading with room.
