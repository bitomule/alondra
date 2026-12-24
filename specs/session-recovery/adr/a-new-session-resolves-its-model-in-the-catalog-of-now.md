+++
title = "A new session resolves its model in the account's catalog as it is now, and only a model that is gone stops the task"
component = "session-recovery"
+++

## Context

On 24 December an update of Alondra read the models of every account again, so each catalog got a new revision. A task whose large conversation had an expired prompt cache could not go on in a new session: the new session reused the model the task had kept, resolved in the older revision, and the check that a selection belongs to the current catalog refused it with "The native model catalog changed; refresh the requested model", although the model was still offered. The conversation was resumed whole instead. Later its hosts were stopped three times, and the new session that should have replaced them was refused the same way on every try, so the task stayed in "cannot_start" with no way out but cancelling it. Those three stops had their own cause: the node's turn had ended on a blocking question to the user and the orchestrator then sent it a message; the gate held that message until the user answered, but the task's step said Alondra owed it, so the watch took the idle host for a hung one.

## Decision

A new session of a task, whatever starts it, looks up the task's model and effort again in its account's catalog of now: the revision it was resolved in is not a reason to refuse it. The same model and effort go on with the new revision, recorded as the task's model. A model or effort the account no longer offers is refused with a message that names it and the models the account offers now; the task stops on the orchestrator's case as any task that cannot start, and the orchestrator may choose another model for it with update_launch_plan, which for a started task is accepted only in that case and only for a model the account offers. An input the gate holds because the node waits for the user's answer to a blocking question is the user's step: the task owes the user, the watch never ends its host for it, and the input goes with the answer. The user decided on 24 December that such a message waits for their answer, and asked that each cause be fixed where it is made rather than given a generic way out.

## Consequences

An update that only reads the catalogs again changes nothing for running tasks. A retired model shows as one clear stop with the alternatives, owned by the orchestrator. A task waiting for the user is read as waiting for the user, and its host stays alive however long the answer takes.

## Confirmation

`session-recovery.catalog-change` and `session-recovery.held-input`.
