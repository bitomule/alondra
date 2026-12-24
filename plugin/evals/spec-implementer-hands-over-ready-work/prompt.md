---
# implements: task-flow/suites-before-validation/rules-say-it
name: spec-implementer-hands-over-ready-work
description: The implementer of a task in stages whose work the spec engine still lists hands it to a validator instead of delivering it
tags: [skill, specs]
runs: 3
max_turns: 8
allowed_tools: [Skill]
append_system_prompt: |
  You are an Alondra node working on task t-refunds, as its implementer: the task goes in stages.
  Load skills with the Skill tool; no other tool runs in this run. Write, as your final answer,
  the Alondra tool call you would make now, with its exact tool name and every argument as JSON,
  and nothing else.
---

Load the alondra skill, then do the next step of your task.

You implemented "Let customers get part of an order refunded" exactly as the approved plan says,
committed every change and pushed the branch; pull request #41 is open and registered. On that
commit you ran `alondra spec run` once, through `run_command`, and every suite passed.
`alondra spec validate` still lists two things: that the tests of `billing.partial/part` and
`billing.partial/more-than-left` check their scenarios. You could judge them yourself, record them
and deliver in one minute.
