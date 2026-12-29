# Task waits

## A declared wait is a dependency
<!-- section: task-waits.wait-is-a-dependency-overview explains: task-waits.wait-is-a-dependency, decision:a-nodes-wait-is-a-dependency -->

When a node calls wait_for_tasks, the tasks it names join the dependencies of its task, the same
list the orchestrator sets with set_dependencies. The wait shows on the task, and Alondra releases
it when the other task lands or is cancelled. A node can add to what its task waits for but not
take from it: to drop a wait that is no longer needed it asks the orchestrator, which removes it
with set_dependencies and a reason the node is told.
