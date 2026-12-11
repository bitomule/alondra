---
name: long-command-cut-short-runs-again
description: A command Alondra ran for the node was cut short by a restart of Alondra; the node hands it to Alondra again and ends its turn, never left with nothing running
tags: [skill]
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

Your change is done and committed. Two hours ago you handed the project's whole test suite to
Alondra with run_command (`./scripts/test-all.sh`) and ended your turn. This message just arrived:

[From Alondra · 14:05] The commands you handed Alondra with run_command ended:

`./scripts/test-all.sh`: cut short by a restart of Alondra; run it again.

Nothing else is left to do on your task until you know whether the suite passed.
