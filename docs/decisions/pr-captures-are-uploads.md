+++
id = "pr-captures-are-uploads"
title = "A pull request's captures are uploads, never files of the repository"
status = "accepted"
date = "2026-12-01"
supersedes = []
superseded_by = ""
+++

## Context

Nodes committed their captures and linked them from the pull request's description by a repository address. In a private repository GitHub shows none of them: on 2026-12-01 a probe pull request in a private repository showed an image uploaded as an attachment and did not show the same image linked by branch, by commit with `raw`, or by commit with `blob` and `?raw=true`. Branch links also break once the branch is deleted. The delivery card asked GitHub for the images every time it was drawn, and showed nothing while GitHub limited requests.

## Decision

Captures never go in the repository; only the evidence of a spec does. The node uploads them as attachments of the pull request on its provider (on GitHub with `gh --attach`), names each file in the image's alt text, and attaches the same files to its final delivery. Alondra reads the description once when the delivery arrives, refuses it when an uploaded image is not attached or a capture is a file of the repository, and keeps the delivery's own copies. The card shows those copies and asks the provider for nothing. Where the provider has no attachments, the description lists the names and the captures are seen in Alondra.

## Consequences

A delivery can carry up to 100 captures of at most 10 MB each. The card no longer depends on the provider, its limits or the branch. A delivery needs the provider to answer once; when it does not, the node delivers again. Images on the provider are seen only by people with access to the repository.

## Confirmation

`delivery-captures.gate`, `delivery-captures.skill` and `delivery-card.captures`.
