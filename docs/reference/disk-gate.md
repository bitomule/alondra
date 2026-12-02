# The disk gate

How Alondra keeps room on the disks its nodes write to.

## What a node reserves
<!-- section: disk-gate.reservation-overview explains: disk-gate.reservation, decision:a-node-reserves-the-average-build-of-its-project -->

Before a node starts, the gate checks that the disk has room for what it may take on top of what
the nodes already at work may still take, plus a line of 5 GB. What a node may take is the average
of the peaks its project's earlier nodes took, measured from the Mac's own samples of the disk and
never under 1 GB. A project measured fewer than three times uses the average of the projects measured
enough, or its own if larger; before any project is measured enough, 8 GB. It is a minimum, not the
worst case: most nodes read, write and run commands without building. A node at work reserves its
estimate less what it already took, and a task counts one estimate however many times it starts,
resumes or hands over to another stage. When the estimates fall short and the disk drops under its
floor, the next turns of the nodes at work wait for room.

## When a reservation ends
<!-- section: disk-gate.release-overview explains: disk-gate.release -->

A reservation follows its task. Once the task is cancelled, done or closing, the gate stops counting
it at its next decision, without waiting for the next reading of the disk, so a task in the queue
never waits for space kept for work that no longer runs.

## Why a task waits for the disk
<!-- section: disk-gate.waiting-reason-overview explains: disk-gate.waiting-reason -->

When the disk has no room for the next task, its line in Tasks says how much is free, how much it
needs and which tasks hold the reserved space: the three that reserve most, by title and size, and
how many more. The orchestrator reads the whole list, and the daemon's log names every task by id.

## Disks that builds write to
<!-- section: disk-gate.build-volumes-overview explains: disk-gate.build-volumes, disk-gate.build-volume-reading, decision:build-volumes-come-from-where-tasks-write -->

Besides the Mac's own disk, the gate watches the other volumes each task writes to: the one of its
project's checkout, of the worktrees of the project's open tasks and of the chosen worktrees folder;
the ones that links in that checkout and those worktrees lead to, at their root and inside their
hidden folders; and the one of any path its node named when it asked to wait for the disk, until the
task ends. A node names that path in `wait_for_machine` when a write failed for lack of space. A
volume that cannot be read, is not mounted, is read-only or is on the network is left out, so it
never stops the queue. A watched volume is low under the same lines as the Mac's own disk, and once
low it needs the same margin to recover. It holds only the tasks that write to it, which wait behind
the others, and the node of a task that waited for the disk comes back only once it has room. Nodes
already at work go on, and Alondra deletes no build output.

## Which disk is full
<!-- section: disk-gate.build-volume-shown-overview explains: disk-gate.build-volume-shown -->

The waiting line of a task held by such a volume names the disk, how much is free and needed, and
the folder or link Alondra reached it through, so the user can free space there, delete a link no
longer in use or unmount the disk. While any watched volume is low, the Mac's disk bar reads the one
with least free space, by name.
