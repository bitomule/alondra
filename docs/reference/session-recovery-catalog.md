# Session recovery: models and held inputs

## A new session and the models of its account
<!-- section: session-recovery.catalog-change-overview explains: session-recovery.catalog-change, decision:a-new-session-resolves-its-model-in-the-catalog-of-now -->

Alondra reads the models each account offers again after an update, a new sign-in or a new version of Claude Code. When a task goes on in a new session, because its prompt cache expired, its session cannot open or Claude never started in it, its model and effort are looked up again in what the account offers now. If they are still offered the task goes on by itself, with no card. If the account no longer offers the model, no host is started for it: the task stops as one that cannot start, and the orchestrator's case names the model and the ones the account offers, so the orchestrator can choose another with update_launch_plan and have the task try again, without cancelling it.

## A message held behind the user's answer
<!-- section: session-recovery.held-input-overview explains: session-recovery.held-input -->

A message that reaches a node while it waits for the user's answer to a blocking question waits for that answer and goes with it. The task reads as waiting for the user, and its host is never stopped for that message nor counted as failed.
