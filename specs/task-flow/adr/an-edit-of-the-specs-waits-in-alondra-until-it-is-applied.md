+++
title = "An edit of a task's specs waits in Alondra until the user applies it, and then counts as approved"
component = "task-flow"
+++

## Context

In a project whose specs Probata reads, the user could only ask the agent to change a spec. To fix a number or a sentence they wrote what they wanted, waited for a new proposal and read it again. The user asked to edit the specs themselves, and an edit takes time: it can be left half written, and meanwhile the agent works, proposes, delivers or merges.

## Decision

A task holds at most one edit by the user: the whole new text of each spec file they changed, with the text each one started from. Alondra keeps it apart from the proposed and the approved specs until the user applies it or discards it.

Applying reads it again with Probata over the task's specs of that moment, and only a reading without errors is applied. While the plan waits, the edit changes the proposal and the plan still has to be approved. Once the plan is approved, the edit is recorded as one more change of the approved specs, made and approved by the user, so it is written, told to the agent and checked at delivery like any other. If the work was being validated or was delivered, it goes back to the agent. Once a merge has started, the edit is refused and kept.

There is never more than one change of specs to decide at once: while the agent prepares one or one waits on its card, an edit can be written but not applied. An edit is compared file by file: it is refused when a file it changes is no longer the one it started from, and a change of any other file does not matter.

An edit is not lost without the user saying so. A plan is not approved while one waits. Taking a final delivery as good asks first, and Alondra does not merge on its own meanwhile. When the task ends, the edit goes with it.

## Consequences

The user changes a spec in one step and the code follows it. Editing late costs a new validation of what the edit touches. A forgotten edit holds an automatic merge until it is applied or discarded. When a file changed under an edit, the user has to discard the edit and write it again on the new text, until joining the two is built. Until a rename moves them, the agent moves the marks of the tests of a renamed rule. The task gains a small piece of stored state, read as empty from what was stored before it.

## Confirmation

`task-flow.spec-edits` and `task-specs-screen.edits-on-the-map`.
