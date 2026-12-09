# What a node leaves running when it delivers

What happens to the commands a node started in the background once it presents its final result
or its session closes. The specs under `specs/task-close/` are the source of truth; where this page
disagrees with one, the spec wins.

## Nothing keeps running after the final result
<!-- section: task-close.delivery-leftovers-overview explains: task-close.delivery-leftovers, decision:a-delivered-node-leaves-nothing-running -->

A node may start commands in the background and end its turn while they run. Before this change,
a command that outlived the node's final result woke the node when it ended: the node took a slot
for a new turn and repeated its report. Closing the session ended only the host's own process
group, so a command in a group of its own kept running as an orphan.

Now a final result Alondra accepts stops every process the node left running and lists each
command stopped in the task's history. The exception is a task that declared work for after the
merge (a release, a publish): its commands keep running, as that work needs them. After the final
result, the end of background work never opens a turn, so the node never repeats its report.
Closing the session ends every process under its host, commands in their own process group
included, and lists them too. If the user sends the result back, the node takes the request in a
new turn as before.
