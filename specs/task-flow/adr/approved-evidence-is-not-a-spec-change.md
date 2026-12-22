+++
id = "approved-evidence-is-not-a-spec-change"
title = "Images an approved evidence pattern matches are not a change of specs"
status = "accepted"
date = "2026-11-30"
supersedes = []
superseded_by = ""
+++

## Context

A final delivery is refused with `specs_differ` when the branch changes, without the user's approval, any file under the specs folder other than the ledger. Captures of a judged scenario now live next to their spec, in `specs/<component>/captures/`, as `evidence-reads-from-the-component-folder-or-the-root` decided. The gate counted them as unapproved specs: a validated task with twelve committed captures matched by its approved `@evidence:` patterns could not deliver. Captures change every time the screen they show changes; asking the user to approve them as specs would make every visual change a spec change.

## Decision

An image (`.png`, `.jpg` or `.jpeg`) that an approved `@evidence:` pattern matches does not count as a change of specs: it may be added, replaced or removed without a new approval. A pattern is approved when the feature file that declares it is held by the branch as the user approved it for the task, or as the base branch holds it. It matches from the component's folder or from the root, as for evidence. The exemption never covers a feature file, a boundary, the settings, a decision, a reference page, an image a spec cites with `@mockup:` or `@diagram:`, nor a file the user approved for the task, which is still compared with what was approved. The user chose this on the change of specs of 2026-11-30.

## Consequences

Captures follow the screens without passing through the user as specs; their judgment still guards them, because a new capture changes the judgment's fingerprint and asks for it again. A pattern only exempts after the user approved it, so an agent cannot widen it to slip in files: a pattern it adds or changes on its own exempts nothing and is itself refused. Patterns written from the root, as in existing tasks, keep exempting their captures.

## Confirmation

`task-flow.evidence-at-delivery`.
