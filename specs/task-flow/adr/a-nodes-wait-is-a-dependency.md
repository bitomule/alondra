+++
id = "a-nodes-wait-is-a-dependency"
title = "A wait a node declares is a dependency of its task, which only Alondra or whoever manages tasks ends"
component = "task-waits"
status = "proposed"
date = "2026-12-25"
supersedes = []
superseded_by = ""
+++

## Context

A wait declared with wait_for_tasks was kept apart from the dependencies of the task. It did not
show among them, set_dependencies neither saw nor changed it, and the node could replace it. A node
whose plan was refused for that wait was told to ask the orchestrator to remove it, which the
orchestrator could not do. Tasks whose every dependency had finished kept waiting with no visible
reason.

## Decision

wait_for_tasks adds the tasks it names to the dependencies of the task. There is no second list of
what a task waits for. A node never removes a dependency: Alondra releases it when the other task
lands or is cancelled, and the orchestrator or the user can take it out with a reason.

## Consequences

A wait is visible wherever dependencies are, and a declared wait ends when the other task lands,
as any dependency does: its pull request merged with no work left, or the task done. Open waits
stored by earlier versions become dependencies when the database is opened.

## Confirmation

`task-flow.wait-is-a-dependency`.
