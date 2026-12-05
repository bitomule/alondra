+++
id = "requested-changes-wait-in-alondra"
title = "Changes asked for on a card's specs wait in Alondra until they are sent together"
status = "accepted"
date = "2026-12-02"
supersedes = []
superseded_by = ""
+++

## Context

The user reviews a plan or a delivery element by element: a component, a spec, a scenario, a decision, a passage of the text. Asking the agent for a change used to mean writing one text for the whole card, or commenting blocks in the terminal's reader, where the comments lived only in that open terminal and were lost when it closed. The other clients could not see them.

## Decision

A change asked for on an element of a waiting plan or final delivery is kept by Alondra with the task, tied to the element by its identifier and its title, until the user sends all of them together as the card's request for changes, or drops them by approving after being asked. A new plan of the same task keeps them; one whose element is gone stays, marked. They are sent once, in one answer, each with what it is about.

## Consequences

Requested changes survive closing the terminal and a restart of the daemon, and every client that draws the map sees the same ones. Approving with changes unsent asks first in every client. A task holds at most 100 waiting changes of at most 4,000 characters each. The domain gains a small piece of stored state per task, read as empty from journals written before it.

## Confirmation

The tests of `task-flow.requested-changes` and `task-specs-screen.requested-changes`.
