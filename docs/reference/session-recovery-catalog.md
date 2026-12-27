# Session recovery: a model that is gone

## Choosing another model for a started task
<!-- section: session-recovery.catalog-change-overview explains: session-recovery.catalog-change, decision:the-orchestrator-replaces-a-model-that-is-gone -->

When a task goes on in a new session and its account no longer offers its model or effort, no host is started for it: the task stops as one that cannot start and keeps its model. The orchestrator's case names the model and the ones the account offers now. The orchestrator can choose one of them with update_launch_plan and have the task try again, without cancelling it: the task goes on in a new session of the model chosen, on the same account, and its line says the earlier model is no longer offered. A started task changes its model only in that case and only to a model its account offers; the user gets no card.
