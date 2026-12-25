+++
title = "A model's window is the one its provider reported, and a record that does not fit goes to a file"
component = "stage-handover"
+++

## Context

The catalogs of Claude, Codex and Antigravity give no context window, so every handover to them had 100,000 tokens. The record of 4 of the 35 tasks measured on 2026-12-24 was larger, up to 215,893 tokens, and a move of one of them to another account stopped on a start problem. Claude and Codex do say the window of the model while a session works. Public lists of models give windows too, but the window Codex reports for a session can be smaller than the one published for its model.

## Decision

Alondra keeps the last window each account's sessions reported for the model they were asked to run, and a handover to that model on that account uses it. The order is the catalog, then the reported window, then 100,000 tokens. When the record of a task that moves to another account does not fit, it goes to a file and the new agent starts from a short text that names it, as after a reset. The user chose the file over trimming the oldest part of the record and over stopping the task.

## Consequences

A model that no session of the account ran yet, and Antigravity, which reports no window, keep the 100,000 tokens. No record is ever trimmed. An agent that gets its record as a file has to search it.

## Confirmation

`stage-handover.budget`.
