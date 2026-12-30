+++
title = "The apps are served apart from the daemon's own work"
component = "app-serving"
+++

## Context

The daemon ran everything on two threads and read the database for its screens through one
connection, shared with the watchers of nodes, accounts and launches. In a log of two days the
screens usually took tens of milliseconds, but 302 took more than 3 seconds and some more than 20,
in bursts where everything stopped together. A sample of the running daemon showed its threads
waiting for that connection and for the lock of the writer.

## Decision

What answers the apps has its own threads, its own read connections and its own turns to read. The
daemon's work and the nodes' reads keep theirs. Changes still go through one writer, which takes
the ones of the user first and lets one of a node through after at most ten of them.

## Consequences

A slow piece of the daemon's work no longer stops a screen. The daemon keeps a few more threads and
connections open, with a bounded cache each. Code that serves an app must not take the reader or the
writer of the daemon's work on its own threads.

## Confirmation

The scenarios of `app-serving.screens` and `app-serving.actions`.
