+++
id = "a-scenario-names-where-it-is-seen"
title = "A scenario names the place where it can be seen, and only a proof from that place or above counts"
status = "accepted"
date = "2026-12-13"
supersedes = []
superseded_by = ""
+++

## Context

A scenario about what a screen shows could be marked as proved by a unit test of the code behind the screen. That test passes while the screen still shows the wrong thing, and the engine counted it as proof. Agents were told in prose that a proof from a place that cannot see the change does not count, but nothing checked it.

## Decision

Every scenario has a place where it can be seen: `test`, `snapshot` or `app`, in that order. A scenario names it with `@seen-in:<place>`, on itself or on its feature; a suite names where its tests look with `seen_in` in its boundary. A proof counts for its own place and every place below it: a passing suite at the place of the suite, a judgment of a capture or a video at any place, a judgment without either only at `test`. A scenario proved only below its place is `seen_below`, never `valid`. A component that declares `screens` in its boundary needs a place for every scenario. The place is left out of every fingerprint.

## Consequences

Authors of a component with screens tag every scenario, usually once on the feature. Tagging re-opens no validation, because the place enters no fingerprint and the check runs on every reading. A suite that mixes tests of different places is split into suites by test file, which costs nothing when they share one command. Places above `app` (a device, a store build) are not modelled.

## Confirmation

`spec-engine.seen-in`.
