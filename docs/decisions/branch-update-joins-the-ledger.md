+++
id = "branch-update-joins-the-ledger"
title = "Bringing a branch up to date joins the spec ledger instead of taking the base's version"
status = "accepted"
date = "2026-12-06"
supersedes = []
superseded_by = ""
+++

## Context

Since `derived-files-take-the-base-version`, Alondra brings a branch up to date by itself when only derived files conflict, and every derived file takes the base's version. For the spec ledger that throws away what the task validated: the entry ends with the base's fingerprints only, so whenever the task's own fingerprint is still the current one on the updated branch, the node is woken to validate again something it had already validated. Ledger entries now keep up to 8 fingerprints and the engine can join two versions of one entry (`ledger-entries-keep-recent-fingerprints`). A merge driver declared in `.gitattributes` joins entries in local merges, but only when each clone registers it, and a code host never runs it.

## Decision

When Alondra brings a branch up to date, every ledger entry both sides changed, including one git could merge line by line and one added on both sides, becomes the engine's join of the two versions, the task's version first. An entry the engine cannot read on either side takes the base's version, as before. Every other derived file, declared with `alondra-derived` in the base's `.gitattributes`, still takes the base's version. Deletions keep their earlier rules: an entry the task deleted stays deleted, one the base deleted ends deleted. When Alondra makes a worktree for a task in a repository with specs, it registers the installed `alondra` CLI as the ledger merge driver if none is registered or the registered program no longer exists; a working one is kept and a failed registration never stops the task.

## Consequences

After an update only the entries whose current fingerprint neither side holds are listed again, so the node is woken only for what really expired. Joining does not certify the merged tree: an entry whose inputs both sides changed still expires and is validated again. Local merges in a prepared repository stop on the ledger only in the cases git never hands to a driver, such as one side deleting an entry the other changed. This decision narrows `derived-files-take-the-base-version` for the ledger; that decision still holds for every other derived file.

## Confirmation

`branch-update.derived-files`, `branch-update.presented-pr`, `branch-update.delivered-pr`, `branch-update.ledger-driver`.
