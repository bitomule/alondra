+++
id = "a-delivered-node-leaves-nothing-running"
title = "A node that presented its final result leaves nothing running"
status = "accepted"
date = "2026-12-09"
supersedes = []
superseded_by = ""
+++

## Context

A node could leave a background command running (a build, a test run, a monitor) and present its final result. When the command ended, Alondra woke the node, which took a slot for a new turn and repeated its report because nothing told it that it had delivered. Closing the session ended only the host's own process group, and every command Claude runs has a group of its own, so such a command kept running as an orphan, using memory and CPU no slot accounted for.

## Decision

A final result Alondra accepts stops every process the node left running, unless the task declared work for after the merge, and the task's history lists each command stopped. After a final result, the end of background work never opens a turn. Closing the session ends every process under its host, not only the host's own group, and lists what it stopped. A result the user sends back resumes the node as before.

## Consequences

A node that wants a command to outlive its delivery must declare it as work for after the merge. Slots and the Mac's memory reflect only nodes that still work. A node that started a release without declaring it loses that release at delivery; the history says so.

## Confirmation

`task-close.delivery-leftovers`.
