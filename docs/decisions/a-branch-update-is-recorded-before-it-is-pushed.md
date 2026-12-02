+++
id = "a-branch-update-is-recorded-before-it-is-pushed"
title = "A branch update is recorded before it is pushed, and carries the delivery to its new head"
status = "accepted"
date = "2026-12-02"
supersedes = []
superseded_by = ""
+++

## Context

Alondra can bring a pull request that is already delivered or accepted up to date with its base when only derived files conflict. The push changes the pull request's head, and the domain takes the acceptance and the authorization to merge away from any delivery whose head changes, because what the user looked at is not what is there now. If Alondra pushed first and recorded afterwards, the first reading of GitHub that saw the new head would take both away, and a restart between the push and the record would leave a pushed branch nobody remembers pushing.

## Decision

Alondra records an update (`branch_refreshes`, machine M-GH-14: planned, pushed, settled or dropped) before it pushes, one per pull request. The reading of GitHub that reports the planned head moves the delivery, the acceptance and the authorization to it and marks the update pushed; a head nobody announced takes them away as before. Once nothing is left to decide, the update is settled. An update still planned when Alondra looks again, and that no push of this run is making, is dropped when GitHub still reports the old head, and moved on when it reports the new one. When the update leaves nothing expired, the accepted pull request is merged at the new head without asking the user again (decision of the user, 2 December 2026); when something expired, the node is told exactly that; any other case goes back as before. Nothing in this decides by time.

## Consequences

A crash at any point leaves a fact to read, never a guess. The user's acceptance moves only to a head Alondra itself pushed from the head they accepted, built from the base's own derived files.

## Confirmation

`branch-update.refresh-record`, `branch-update.delivered-pr`.
