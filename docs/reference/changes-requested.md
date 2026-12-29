# A delivery sent back for changes

What a task shows once the user asks for changes on its delivery. The specs under
`specs/task-flow/` are the source of truth; where this page disagrees with one, the spec wins.

## What a delivery sent back for changes shows
<!-- section: requested-changes.changes-requested-overview explains: requested-changes.changes-requested -->

A delivery the user sent back for changes waits for nobody: the task reads as running and, while
its node works on the changes, as working, whether the node is in a turn or its turn ended and the
command it left running goes on. The state, the task list and detail of the apps and the overview
the orchestrator reads all take this from one place, the domain's reading of the task's delivery
and its node's session, so they cannot disagree. When the node presents again the task is back in
review with the new delivery. A reply on the result is not a request for changes and is outside
this section.
