+++
id = "a-merged-stack-is-rebased-onto-the-default-branch"
title = "After a squash merge, the next pull request of a stack is rebased onto the default branch"
status = "accepted"
date = "2026-12-14"
supersedes = []
superseded_by = ""
+++

## Context

Alondra merged a stack bottom up and only changed the base of the next pull request to the default branch. After a squash merge that pull request still carried the commits of the one below, which the default branch holds as one new commit, so it conflicted and went back to its node, round after round. Graphite merges a stack bottom up and, after each merge, rebases the next branch onto the default branch dropping the commits already merged, pushes it and changes its base; only real conflicts need a person (https://graphite.com/docs/merge-pull-requests). spr folds the whole stack into one merge and closes the other pull requests (https://github.com/ejoffe/spr). GitHub retargets dependent pull requests when a merged head branch is deleted, but does not rebase them (https://github.blog/changelog/2020-05-19-pull-request-retargeting).

## Decision

Alondra merges a stack bottom up, one merge per pull request. Once a pull request is merged, Alondra replays the commits of the next one that are not in the merged head onto the new tip of the default branch, in git's objects without touching a worktree, records the update before pushing it with a lease on the head it read, sets the base to the default branch and merges it when the user accepted it. A conflict in a file that is not derived goes back to the node. The user chose this over folding the stack on 14 December.

## Consequences

Each pull request keeps its own card and its own merge. A train of n pull requests costs n merges and n - 1 pushes, and wakes no node unless a real conflict or an expired ledger entry appears.

## Confirmation

`branch-update.stacked-pr`, `task-flow.stacked-delivery`.
