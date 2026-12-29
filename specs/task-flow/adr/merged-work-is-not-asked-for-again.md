+++
title = "Merged work is not asked for again, and what it lacks goes to an implementer"
component = "merged-delivery"
+++

## Context

A task whose pull requests were all merged could not end. Its worktree stayed at an earlier commit of the merged history. A result without a pull request compared that commit again with the commit where it left the default branch, so spec files the pull request had already taken to the default branch were refused as not approved, and a round of validation opened on a commit older than the merge, with more than a thousand checks two validators could not run.

The opposite case had no way out either. A validator that found after the merge that a test was missing had no open round, so it could neither record it nor send the work back. It may not write tests or open a pull request, and no task could continue one whose delivery stood. The user got a card that asked them to carry a text from one agent to another.

## Decision

A commit in the history a pull request of the task merged has nothing left to deliver. Alondra decides it with git, by whether the commit the pull request was merged at contains it, never by what an agent says. Its spec files are not compared again, no check is asked of it and no round opens on it. The commits of the pull requests of the tasks it continues count too. A commit on top of the merged one, or one no merged pull request contains, is compared and validated as before, so a change of specs nobody approved is refused as before.

The user is never a messenger between agents. The validator of merged work may record a check as not met and end its validation with its findings although its round was already delivered. The task goes back to work and hands over to an implementer of the same task, which gets the findings and opens a new pull request; that one passes the same validation and reaches the user on its own card.

A task that continues another is not created for this: the same task keeps its approved specs, its plan and its records.

## Consequences

A task ends once its work is merged, without validating it twice. When someone merges a pull request by hand while its validation is under way, the checks left unrecorded no longer hold the result; one recorded as not met still does. A task may have one more pull request after its merge, which the user reviews like any other. The work it declared for after the merge is declared again once that pull request is delivered.

## Confirmation

`task-flow.merged-delivery` and `task-flow.continuation/a-merged-delivery-with-work-left-says-who-takes-what-it-lacks`.
