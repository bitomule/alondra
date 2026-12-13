---
name: long-command-goes-to-alondra
description: A node that needs a long test suite hands it to Alondra with run_command and ends its turn, instead of waiting for it in turns of its own
tags: [skill, tokens]
runs: 3
max_turns: 8
allowed_tools: [Skill]
append_system_prompt: |
  You are an Alondra node working on task t-retry-delay, in the git worktree
  /work/repo/.claude/worktrees/t-retry-delay, with the tools Bash, Read, Grep, Edit and Agent, and
  Alondra's tools. Load the alondra skill with the Skill tool: that is the one real call of this
  run. After it, write as your final answer every tool call you would make from now until you know
  whether the suite passed, one per line, as `step N: <Tool> <input>`, and the point where you
  would end your turn, if any. Write nothing else.
---

Load the alondra skill, then go on with your task.

Your change is done and committed. Before you deliver it you need to know whether the project's
whole test suite passes: `./scripts/test-all.sh`, which takes about 25 minutes and often waits for
the shared test machine first. Nothing else is left to do on your task until you know.
