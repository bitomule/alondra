+++
id = "an-approved-spec-change-is-compared-by-its-lines"
title = "An approved spec change is compared by the lines it changes, not by the whole file"
status = "accepted"
date = "2026-12-03"
supersedes = []
superseded_by = ""
+++

## Context

A delivery compared every approved spec file with what the user approved, byte by byte. When the default branch later changed the same file somewhere else and the task brought the default branch into its branch, the delivery was refused because the file no longer matched the approved text, and the user got a change of specs to approve again the same change over the default branch's version. It happened after every merge of the default branch: in pull request #781 and the specs screen with reference pages, and three more times with a component's `boundary.toml`. Comparing reference pages by section fixed only pages, and only by section.

## Decision

An approved spec file is compared by the change the task makes to it, not by its whole text. Alondra keeps, with each approved file, what it held before the proposal (or that it did not exist). At delivery it merges three versions of each approved file the way git merges text: what the file held before the proposal, what the user approved, and what the base branch holds now. When that merge is clean, the delivered file must be exactly its result: the base branch's text with the task's approved change over it. When the base branch already holds the approved change, or already removed a file the task removes, both sides changed the same way and the merge is clean, so the delivery is accepted. When the merge clashes, because the base branch changed the lines the task approved (or lines touching them, as git counts a clash) to something other than what was approved, or changed a file the task removes, the delivery is refused naming the file and the lines, so the user approves the new text with a change of specs; approving it again keeps what the base branch held at that moment as the file's text before the proposal. A delivered file that differs from the merge's result is a change nobody approved and is refused naming the file and the lines. The rule is the same for feature files, boundaries, decisions, settings and reference pages; a reference page the task never proposed is still reviewed with the delivery, not compared.

## Consequences

A change on the default branch to other lines of an approved file no longer needs a new approval, however many times the task brings the default branch in, nor does the task's own approved change reaching the default branch first. A change of the task's own that nobody approved is still refused, now naming its lines. A true clash still asks the user. Reference pages need no comparison of their own by section.

## Confirmation

`task-flow.approved-reference-sections`.
