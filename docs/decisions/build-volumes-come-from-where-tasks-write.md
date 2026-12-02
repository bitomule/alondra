+++
id = "build-volumes-come-from-where-tasks-write"
title = "The volumes the disk gate watches come from where tasks write"
status = "accepted"
date = "2026-12-01"
supersedes = []
superseded_by = ""
+++

## Context

The gate measured only the Mac's own disk. A build volume filled up completely, a build tool failed to start there, and Alondra told the node that waited that the Mac was fine again. Builds may write to other volumes in many ways: a worktree stored there, a link from the checkout to an output folder, or a setting of a build tool that leaves no trace in the checkout.

## Decision

No path is configured or built in, and no build tool's settings are read. The gate watches the volumes of a task from three sources: the folders where it writes (its project's checkout, the worktrees of its project's open tasks and the chosen worktrees folder); where the links of that checkout and those worktrees lead, at their root and one level inside their hidden folders except ".git"; and the paths its node names when it waits for the disk, until the task ends. Only a volume that can be read, is local and can be written counts. A low one holds only the tasks that write there. Alondra deletes nothing and keeps no list of ignored volumes: the waiting line names the disk and the way to it.

## Consequences

A build tool that links its output from the checkout is seen without Alondra knowing the tool. One that leaves no link is seen only once a node names the path that failed. A stale link to a full volume holds its project until the link is deleted, space is freed or the volume is unmounted. The gate reserves builds' estimates only on the Mac's own disk, whose samples measure them; other volumes only need to be over the low line.

## Confirmation

`disk-gate.build-volumes` and `disk-gate.build-volume-reading`.
