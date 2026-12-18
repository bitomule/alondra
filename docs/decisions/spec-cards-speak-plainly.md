+++
id = "spec-cards-speak-plainly"
title = "A card about specs shows a plain summary its author writes from the engine's views"
status = "accepted"
date = "2026-12-18"
supersedes = []
superseded_by = ""
+++

## Context

The card that asked to approve a change to approved specs showed the implementer's reason in English, then each changed file by its path with the whole scenario before and after, and the files its boundary owns. A person could not tell from it what behaviour changed. The card of a lasting decision showed its context and consequences as written for the repository, and the cards of a validation that did not pass named scenarios by their identifiers.

## Decision

Whoever drafts a change to approved specs or proposes a lasting decision also sends a summary: a headline of what changes, why, one to six blocks (before and after, table, Mermaid diagram, image, short text) and an optional one-line technical note, in the user's language. The domain checks its shape and limits, never its words. The author builds it from the spec engine's views of the change, which the tool `spec_view` gives marked against the worktree, so it speaks at the level of behaviours and cases. The card shows only that summary and its buttons; files, paths, boundaries and steps live in the specs screen. Text Alondra adds to these cards names scenarios and specs by their titles.

## Consequences

A change or decision without a summary is refused, so an author spends one more step on it; changes stored before this read as their reason and the titles of the specs they touch. Clients that do not draw the map lose the file sheets on these cards; the map keeps them. Opening the specs screen from the card, and the same summary on plan cards, follow in later work once the terminal's specs screen lands.

## Confirmation

`spec-summaries.summary`, `spec-summaries.card` and `spec-summaries.spec-view`.
