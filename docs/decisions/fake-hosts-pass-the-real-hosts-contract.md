+++
id = "fake-hosts-pass-the-real-hosts-contract"
title = "Fake agent hosts pass the same contract as the real ones, and no test starts a real host"
status = "accepted"
date = "2026-12-08"
supersedes = []
superseded_by = ""
+++

## Context

Version 0.3.85 made the real agent host send "host_state" when a client attaches and at every state change of a turn. The orchestrator's batch host skips those events, and the store required consecutive cursors for batch reports, so every orchestrator batch failed from 0.3.85 on (1684 batches). The orchestrator's tests ran on a fake host that never sent "host_state", and the test on the real Claude host checked cursors without the store, so the host and the store were never tested together. Tests that start real hosts or a real daemon are slow and were left out of the default run, which is how another break reached a release.

## Decision

One contract pins the journaled events the real Claude host, the real Codex host and the real Antigravity host send on attach and over a whole turn. The same contract runs against each real host, started as it ships with a scripted stand-in for the native CLI, and against its Rust fake. Both runs are part of "bazelisk test //...". The orchestrator's and the daemon's tests use only fakes that pass the contract, and the orchestrator's batches are tested through the SQLite store. No test starts a real orchestrator, a real daemon or a real agent host against a real model: the two real-host test targets are removed once each of their cases runs on a fake. Antigravity had no fake host and its node cases ran only on the real one, so it gets a fake host that passes the contract, and those cases run on it; what the real Antigravity host does with agy stays in the host's own tests.

## Consequences

A change to a real host that its fake does not copy fails the pull request that makes it. Adding an event to a host means changing its fake in the same pull request. A behaviour only a real host combined with a real native CLI shows is out of this contract: the native tests of the opt-in suite cover the native CLIs.

## Confirmation

Adding one "host_state" to the real Claude host's turn without copying it in the fake fails the contract naming its position; an orchestrator batch on the fake Claude host recorded through the store fails with the store's former consecutive-cursor rule and passes with the current one; "bazelisk query" finds neither "//crates/engine-sdk:engine_sdk_host_test" nor "//crates/alondrad:codex_adoption_process_test"; the Antigravity node cases pass in "bazelisk test //..." on the fake Antigravity host.
