+++
id = "ended-task-cards-keep-their-text"
title = "The cards of an ended task keep their whole text on disk"
status = "accepted"
date = "2026-12-07"
supersedes = []
superseded_by = ""
+++

## Context

To save memory, the retention pass cut the cards of done and cancelled tasks: each body became its
title line, the content's body went, options lost their descriptions and a final result kept 4,000
characters. Once an ended task's cards live on disk and leave memory, cutting them saves no memory
and leaves whoever reads them back a shortened text. The cards of ended tasks take about 12 MB
of the domain database for 2,000 tasks.

## Decision

A card of a done or cancelled task keeps all its author wrote. The retention pass no longer cuts
the cards of ended tasks; cards already cut stay as they are. Tasks that build on an ended one
still read at most 4,000 characters of its final result.

## Consequences

Whoever reads a card of an ended task back from disk gets all its text. The domain database keeps
the text of every card, about 6 KB per ended task; the 30-day summary of the journal is what keeps the disk in
check. Cards cut before this change keep their mark that they were shortened.

## Confirmation

`daemon-memory.ended-details/ended-cards-keep-their-text`.
