+++
id = "every-changed-file-has-a-spec"
title = "In a project with specs every changed file is covered by a spec or ignored"
status = "accepted"
date = "2026-11-30"
supersedes = []
superseded_by = ""
+++

## Context

Deliveries in a project with specs warned about files changed outside the components of the task's specs, and went out anyway. The warning listed hundreds of generated records next to the few code files that really had no spec, so nobody read it, and code without a spec kept changing.

## Decision

Every file a delivery changes is covered by a component's boundary, lies in the folders of specs, decisions or reference, or matches the ignore list in `alondra.toml`. A final result with a pull request whose commit changes any other file is not presented. Covering a file or ignoring it is a change of specs the user approves. The ignore list lives in `alondra.toml`, the only source of a project's spec settings.

## Consequences

In a repository whose specs cover little of its code, nearly every task has to extend a boundary, with the scenarios that say what the files do, before it can deliver. Generated files are declared once in the ignore list. Cards no longer list files without a spec, because such a delivery never reaches the user; they only count the ignored files.

## Confirmation

`spec-engine.coverage`, `task-flow.uncovered-files` and `delivery-card.ignored-files`.
