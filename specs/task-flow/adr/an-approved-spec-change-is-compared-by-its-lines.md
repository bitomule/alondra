+++
title = "An approved spec change is compared by the lines it changes, not by the whole file"
component = "approved-specs"
+++

## Context

A delivery compared every approved spec file with what the user approved, byte by byte. When the default branch later changed the same file somewhere else and the task brought the default branch into its branch, the delivery was refused because the file no longer matched the approved text, and the user got a change of specs to approve again the same change over the default branch's version. It happened after every merge of the default branch: in pull request #781 and the specs screen with reference pages, and three more times with a component's `boundary.toml`. Comparing reference pages by section fixed only pages, and only by section.

Comparing by lines still asked every delivered commit for every approved file. A task with two pull requests, one that had merged its specs and went on with another, one that delivered a text after its pull request merged, and one whose approved lines the default branch had removed were all refused for a file they did not touch.

## Decision

An approved spec file is compared by the change the task makes to it, not by its whole text. Alondra keeps, with each approved file, what it held before the proposal (or that it did not exist). At delivery it merges three versions of each approved file the way git merges text: what the file held before the proposal, what the user approved, and what the base branch holds now. When that merge is clean, a delivered file that carries the change must be exactly its result: the base branch's text with the task's approved change over it. When the base branch already holds the approved change, or already removed a file the task removes, both sides changed the same way and the merge is clean, so the delivery is accepted. When the merge clashes, because the base branch changed the lines the task approved (or lines touching them, as git counts a clash) to something other than what was approved, or changed a file the task removes, a delivery that carries the change is refused naming the file and the lines, so the user approves the new text with a change of specs; approving it again keeps what the base branch held at that moment as the file's text before the proposal.

A delivered file exactly as its base has it carries no change. It is refused as missing only when the approved change still applies over the base and no pull request of the task, open, merged or closed, carries it: the user decided on 24 December that such a delivery is refused saying which file is missing, and that a pull request is delivered without the specs that only closed pull requests stacked above it carried. A task with no open pull request and one already merged owes nothing. A delivered file that differs both from the merge's result and from its base is a change nobody approved and is refused naming the file, the lines and the pull request. The rule is the same for feature files, boundaries, decisions, settings and reference pages; a reference page the task never proposed is still reviewed with the delivery, not compared.

## Consequences

A change on the default branch to other lines of an approved file no longer needs a new approval, however many times the task brings the default branch in, nor does the task's own approved change reaching the default branch first. A change of the task's own that nobody approved is still refused, now naming its lines. A true clash still asks the user. Reference pages need no comparison of their own by section. A task splits its approved specs among its pull requests as it needs. An approval the default branch left without the lines it changed is dropped without asking.

## Confirmation

`task-flow.approved-reference-sections`, `task-flow.approved-specs-across-prs`.
