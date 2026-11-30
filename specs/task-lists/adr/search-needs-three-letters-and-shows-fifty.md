+++
id = "search-needs-three-letters-and-shows-fifty"
title = "Search starts at three letters and shows the 50 most recent matches"
status = "accepted"
date = "2026-11-29"
supersedes = []
superseded_by = ""
+++

## Context

Opening the search asked it with no text, which matched every task, about 2,200 on a real
daemon. The view went over the 744 KiB a view may weigh and was refused, and the terminal kept
asking it again. The Mac already waited for three letters before searching.

## Decision

A search with fewer than three letters, counted after trimming spaces, matches nothing and says
so. A search shows at most the 50 matches whose task changed state last, newest first, and its
heading says how many matched in all. There is no next page: the user narrows the text to see
others.

## Consequences

The search view always fits its budget. The terminal does not ask a search under three letters.
The Mac shows at most 50 results.

## Confirmation

The scenarios of `task-lists.search` and `tui-task-lists.search`, and the budget scenario that
searches 2,200 matching tasks.
