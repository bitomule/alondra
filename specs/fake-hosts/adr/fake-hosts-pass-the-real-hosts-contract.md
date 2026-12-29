+++
title = "Fake agent hosts pass the same contract as the real ones, and no test runs an agent on a real model"
component = "fake-hosts"
+++

## Context

Version 0.3.85 made the real agent host send `host_state` when a client attaches and at every state change of a turn. The store required consecutive cursors for the orchestrator's batch reports, so every batch failed from then on, 1684 in all. The orchestrator's tests ran on a fake host that never sent `host_state`, and the test on the real Claude host checked cursors without the store, so the host and the store were never tested together. The tests that started real hosts or a real daemon were slow and stayed out of the whole run, which is how another break reached a release.

## Decision

One contract pins what the real Claude, Codex and Antigravity hosts announce and the journaled events they send on attach and over a whole turn. It runs against each real host, started as it ships with a scripted stand-in for the native agent, and against each of its Rust fakes. Every run is part of `bazelisk test //...`. The orchestrator's and the daemon's tests use only fakes that pass the contract, and the orchestrator's batches are tested through the SQLite store. The tests that ran the engine on real hosts are removed once each of their cases runs on a fake host or in the host's own Node tests. What the real Antigravity host does with `agy` stays in the host's own tests.

## Consequences

A change to a real host that its fake does not copy fails the pull request that makes it, so an event added to a host is added to its fake in the same pull request. What only a real host with a real native agent shows is out of the contract: the native tests, tagged `manual`, cover the native agents.

## Confirmation

One more `host_state` in the real Claude host's turn, not copied in its fakes, fails the contract. A batch on the fake Claude host recorded through the store fails with the store's former rule of consecutive cursors and passes with the current one. No test target is one of the three removed ones.
