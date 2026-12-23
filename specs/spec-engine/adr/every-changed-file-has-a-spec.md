+++
title = "In a project with specs every changed file is covered by a spec or ignored"
component = "spec-engine"
+++

## Context

Deliveries in a project with specs warned about files changed outside the components of the task's specs, and went out anyway. The warning listed hundreds of generated records next to the few code files that really had no spec, so nobody read it, and code without a spec kept changing.

Later the delivery refused such files while continuous integration and releases never looked at them: a line that did not compile, in a file no spec names, left the validation clean.

## Decision

Every file a delivery changes is covered by a component's boundary, lies in the folders of specs, decisions or reference, or matches the ignore list in `alondra.toml`. In a project Probata reads, a file is covered by the comment in it that names a component or a rule, by a check that reads it or by a component that exempts it. A final result with a pull request whose commit changes any other file is not presented. Covering a file or ignoring it is a change of specs the user approves, except for a comment that names a component or a rule that already exists. The ignore list lives in `alondra.toml`, the only source of a project's spec settings.

The delivery, continuous integration and a release of a project Probata reads apply this rule with the same code, through `alondra spec validate`.

Specs are added little by little: the rule looks only at the files a change touches, and whoever touches a file without a spec adds it in the same pull request. A mechanical change over many files has no exception: it is split by component, and each pull request brings the specs of the files it touches.

## Consequences

In a repository whose specs cover little of its code, nearly every task has to name a component in the files it touches, or write the component with the scenarios that say what they do, before it can deliver. Generated files are declared once in the ignore list. Cards no longer list files without a spec, because such a delivery never reaches the user; they only count the ignored files.

## Confirmation

`spec-engine.coverage`, `task-flow.uncovered-files`, `delivery-card.ignored-files`, `spec-cli.changed-files` and `ci.changed-files`.
