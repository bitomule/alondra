+++
title = "A reading of specs is made smaller, not limited or moved to another process"
component = "spec-reading"
+++

## Context

The service reads specs with the Probata library inside its own process. Measured on 30 December 2026 on this repository, with about 3,390 rules, reading one commit took the process to 422 MB and four at once to 1,127 MB. Two things made up most of it: Probata held the whole ledger of validations several times over, 38 MB of text in about 4,600 files, to look at a few of them, and it copied the list of what each check rests on for every check. macOS keeps charging the service part of the memory it freed, so each peak leaves it bigger.

## Decision

Probata reads each file of the ledger when something asks for it and shares one list of inputs between the checks that rest on the same files. The service sets no limit on how many readings run at once and gives none of them priority: they start as they arrive.

What the service keeps of the specs it read has a ceiling in bytes, and the maps of specs its tasks keep are held as text.

Reading in a process of its own that ends with each reading was rejected: the Mac would still need the same memory while it lasts. A limit of two readings at a time was rejected: an agent would wait for the readings of others.

## Consequences

Readings at once still add up, each with less. Enough of them at the same moment can take the service past its ceiling for as long as they last. A map kept as text is parsed again each time a card draws it.

## Confirmation

`spec-reading.reading-memory`, `spec-reading.kept-answers`, `edit-notice.notice-memory`, `daemon-memory.spec-maps`, and the hourly line of `daemon-memory.hourly-line` on a service in use.
