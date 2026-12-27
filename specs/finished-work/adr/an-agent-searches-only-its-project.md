+++
title = "An agent searches only the finished work of its task's project"
component = "finished-work"
+++

## Context

Finished work holds what the user asked and decided in every project, private ones included. An
agent works on one project, often in a public repository, and may copy what it reads into a commit
or a pull request. The orchestrator decides across projects and needs to see them all.

## Decision

The daemon decides what a search may reach from the credential of who asks, never from an argument:
the orchestrator reaches every project, and an agent only the project of its task. A request belongs
to the project it was sent to, or to the one all its tasks share; any other is the orchestrator's
alone. Work out of reach is answered like work that does not exist.

## Consequences

An agent that needs something from another project asks the orchestrator. Finished work without a
project is found only by the orchestrator.

## Confirmation

The rules of `finished-work/access`.
