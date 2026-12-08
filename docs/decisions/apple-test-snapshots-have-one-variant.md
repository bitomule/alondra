+++
id = "apple-test-snapshots-have-one-variant"
title = "Apple test snapshots are recorded in English, light, at the default text size only"
status = "accepted"
date = "2026-12-08"
supersedes = []
superseded_by = ""
+++

## Context

The Apple snapshot tests recorded most screens in light and dark, in English and Spanish, and many
at a larger accessibility text size: 1288 reference images, 831 MB in every checkout, re-recorded
1284 times in a month. Every task's worktree carried all of them. The dark, Spanish and larger-text
references caught few regressions that the English light reference and the localization tests did
not, and every visual change re-recorded several images per screen.

## Decision

The maintainer decided on 2026-12-08 that a test snapshot is recorded once per component and once
per full view, in English, light appearance and default text size. The snapshot helpers record no
other variant, and a check over the tracked reference images fails on any other variant. A test
that only recorded Spanish is moved to English when its view has no English snapshot, and removed
when it has one. Nothing moves to Git LFS or another store, and images are not compressed: only the
number of variants drops.

The captures a pull request shows the user (light and dark, each changed language) are evidence for
the review, generated for the pull request description and never committed as test references.
They do not change.

## Consequences

A checkout carries about a tenth of the reference images. Dark mode, Spanish and larger text are no
longer covered by snapshot tests: the localization tests (every Spanish string present, plurals),
the accessibility tests that read no image, and the pull request captures cover them. A layout bug
that only shows in dark or in a longer language is seen in the pull request captures, not by a test.

## Confirmation

`legacy.apple-test-snapshots`.
