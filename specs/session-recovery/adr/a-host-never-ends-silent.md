+++
title = "A host never ends silent: every end has a typed outcome, failures are counted and Alondra takes the case"
component = "session-recovery"
+++

## Context

On 2026-12-21 the host of a task resumed a session that was not there, exited with code 0 without a word, and was started again and again: Alondra's own stop of a silent host did not count toward any limit since 2026-12-20, and its slot was never freed. The task's folder, inherited from the task it continued, had been deleted; Alondra refused to recreate it because the folder was not named after the task, and the card it showed offered only to cancel. Other harnesses studied on 2026-12-21 treat a stream that ends without a result as a failure, check that a session exists before resuming it, tie the end of a process to the exact process instance, count failed starts with a limit of 3 and reconcile running work at start.

## Decision

A host that ends without the result of its turn has failed, whatever its exit code; the lifecycle records a typed outcome (ended without result, session missing, start failed, stopped by Alondra, Alondra restarted) in the same transition that records the host dead. The end of a host takes no slot away from its task: the input stays owed and the next host takes it. A missing session goes on in a new session at once and is never resumed again. A lost folder is recreated where it was for any folder the task records, its own or inherited, and otherwise made anew on the worktrees volume from the task's branch, or from the default branch when its pull request is merged. Failures in a row, a start that never ran and a host that started and never answered included, are counted; a restart of Alondra does not count. After 3 in a row the resumed session is replaced by a new one, and after 3 more the task goes to the state "cannot_start", owned by the orchestrator, which tries again once on each event that may change the cause; meanwhile the task lends its slot, as every task nobody can move, and each new attempt goes on in it. Liveness is alive, dead or unknown, and only a proved death lets another host start or a folder go. No card about a lost host reaches the user, with one exception: a launch Alondra refuses before starting the host process and refuses again in the new session, where only the user can choose another account or cancel (`a-refused-launch-goes-on-in-a-new-session`). A signed-out account and a full disk keep their own way out. The user decided on 2026-12-21 that there are no lost-host cards but root fixes in the types and the domain, and chose these six mechanisms with the orchestrator owning the limit.

## Consequences

The user no longer decides about hosts; a task that cannot start shows that state and the orchestrator works on it. A task whose hosts fail counts as working for at most 6 failures in a row, and then lends its slot. Moving a task to another account is offered only by the card of a launch refused twice. Counting Alondra's stops again narrows the change of 2026-12-20 to restarts only.

## Confirmation

`session-recovery.host-outcome`, `session-recovery.never-starts`, `session-recovery.lost-folder` and, for the exception, `session-recovery.refused-launch`.
