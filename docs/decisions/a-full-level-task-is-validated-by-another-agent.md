+++
id = "a-full-level-task-is-validated-by-another-agent"
title = "A task without stages proposes its own specs, and work of level full is validated by another agent"
status = "accepted"
date = "2026-11-30"
supersedes = ["one-agent-may-validate-its-own-specs"]
superseded_by = ""
+++

## Context

A task without stages may propose its own specs and, until now, its agent validated its own work at any level. The delivery said «Validated by the same agent that did the work» and nothing followed from it, also at level full, the level meant for work with a new boundary or a risk of concurrency, security or migration of stored data. On 2026-11-30 the user decided that work of level full must be validated by an agent other than the one that did it, started by Alondra.

## Decision

A task without stages may change specs: its agent proposes them with propose_specs and presents a plan that carries them, and the user approves them on that plan's card. At level light the same agent then validates its work, through the same round and gate as a task in stages. At level full, ready_for_validation hands the round to a new agent that Alondra starts in the same worktree as its validator, exactly as in a task in stages; the agent that did the work ends its turn and can record nothing in that round. The delivery card says which of the two validated it.

## Consequences

Light work stays cheap: one agent. Full work costs a new agent per validation round, and a round sent back costs one more for the fix, in exchange for a check by an agent that did not write the code. A task without stages of level full no longer records one execution only. A round its own agent already validated when this change arrives finishes as it started; the next one follows the new rule.

## Confirmation

`task-flow.specs-without-stages` and `task-flow.full-level-validator`.
