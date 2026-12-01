+++
id = "an-approved-reference-page-is-compared-by-section"
title = "An approved reference page is compared by section, not by its bytes"
status = "accepted"
date = "2026-12-01"
supersedes = []
superseded_by = ""
+++

## Context

A delivery compared every approved spec file with what the user approved, byte by byte. A reference page holds the sections of many specs. When a task approved its section and the default branch later changed another section of the same page, the rebased delivery was refused because the page no longer matched the approved file, and the implementer had to ask for an amendment only to approve again text that came from the default branch. It happened in the pull request #781 and in the specs screen.

## Decision

An approved reference page is compared by section. Alondra keeps, with each approved file, what it held before the proposal, so it knows which sections the task added, edited or removed. At delivery those sections must be exactly as approved (a removed one, absent), and every other part of the page (the other sections, the text before the first section, and their order) must be exactly as on the base branch. When the base branch already holds a section the task changed exactly as approved, or no longer holds one the task removed, it is no clash and the delivery is accepted: that is what the base branch holds once the task's first pull request with the page merges, or once the task below a stacked task merges. When the base branch changed a section the task approved to something other than what was approved, the delivery is refused and names it, so the user approves the new text with an amendment; approving the page again compares each section the task changes with what the base branch holds at that moment. Feature files, boundaries, decisions and settings keep being compared whole, and reference pages the task never proposed are still reviewed with the delivery, not compared.

## Consequences

A change on the default branch to another section of an approved page no longer needs a new approval, nor does the task's own approved text reaching the default branch first. A change of the task's own that nobody approved is still refused, now naming the section. A true clash, the default branch changing the same section to something other than what the task approved, still asks the user. A spec file of another kind that the default branch changes still needs an amendment.

## Confirmation

`task-flow.approved-reference-sections`.
