+++
title = "A worktree outside Alondra's folders is the agent's when its task recorded it and git made it while the task was open"
component = "task-close"
+++

## Context

A closing task released only worktrees in the folders where Alondra keeps them: `.claude/worktrees` of a repository, or a worktrees folder with the record of that same repository. An agent that opens a pull request in another repository makes its worktree with git wherever it likes and names it to Alondra, which records it. When the folder had no record, or the record of another repository, the close took the worktree for the user's own, left it on disk and never looked at it again.

The task's record alone does not prove who made a worktree: an agent can also enter one the user already had.

## Decision

A worktree outside Alondra's folders is the agent's when both hold:

- a task recorded it as made by its agent or by a subagent, that task or an earlier one it took the worktree over from;
- git made it while that task was open. The time is the one the disk keeps for git's record of the worktree, compared with when the task was created and, for a task that ended, when it ended.

It is then released with the rules of every other worktree: removed when nothing is unsaved, with its branch kept; asked about on the unsaved work card otherwise; left alone while another program locks it or another open task works in it. Without both proofs it is the user's own and stays. A main checkout is never removed. When the disk cannot say when the worktree was made, there is no proof.

Each start of the daemon applies the same rule to the worktrees that older versions recorded as the user's own.

## Consequences

A worktree the user makes by hand while a task is open, and that the agent of that task then records as its own, counts as the agent's: it goes only when nothing in it is unsaved, and its branch stays. A worktree copied or restored from a backup gets a new time on disk, so it stays until the user removes it. The first start after an update removes leftovers of earlier versions and may raise one card per task with unsaved work.

## Confirmation

`task-close.agent-made-worktrees`.
