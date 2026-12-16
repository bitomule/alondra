+++
id = "a-running-task-always-says-what-it-waits-for"
title = "A running task always says what it is doing or what it waits for"
status = "accepted"
date = "2026-12-14"
supersedes = []
superseded_by = ""
+++

## Context

A task in progress read as running whatever its execution did: any started task with no card was
running. In ten days of the daemon's log, 448 of 710 times a host rested with nothing in it, the task
still read as running while it waited for its own commands (161), its account's usage limit (182),
other tasks (33), the disk (7) or a pause of the user (13), or for something no longer legible (46).
A task whose turn the disk held and whose host rested with no message pending had no way back: the
gate let a held session return only through a pending input, on a ten-second pass. 4,072 hosts
started and closed without their Claude saying anything, among them hosts started while memory or
the disk held the turn, closed after two idle minutes with the user's message still unhanded. The
command line told the user to resume a task that Alondra resumes by itself.

## Decision

Running always carries one reason from a closed list: working, commands, disk, memory, turn, usage,
provider API, tasks, an Alondra step, or paused by the user. A task whose own commands run is
working, not waiting: every screen shows it as working with the commands it runs, whether or not
its host rests. The reason is a type of the task's lifecycle, stored with the task, and a running
task with no host and no reason cannot be built. A task the gate holds for the disk, memory or a
slot gets no host until the gate gives it its turn, and a host is never closed while it holds an
input it has not handed. A reading of the disk that finds room above its floor and margin is the
event that ends a wait for the disk. The command line names the wait of the task a message is kept
for, and asks the user to resume only a task the user paused.

## Consequences

Every screen reads the same reason from the read index. The task list gains a reason column that
the store decodes as absent for rows written before it, and those rows read the reason their
lifecycle gives. No host starts only to be closed while the turn is held. A wait for the disk ends
whether or not a message waits, with no timer. The state-machine inventory declares the new
reasons and their transitions, and the machine model checks the invariant on every history it
generates.

## Confirmation

The property test of the machine model that no history leaves a running task with no host and no
reason; the disk-gate tests that a reading with room wakes a resting task and that no host starts
while readings find no room; the tests that a kept message is handed exactly once on the turn and
that a host with an unhanded input is not closed. Each fails with the change removed.
