---
# implements: design-choices/the-guide-offers-several-designs-and-never-requires-them
name: small-change-without-designs
description: A small change to an existing screen goes on without designs to choose from
tags: [skill, ask]
runs: 3
max_turns: 8
allowed_tools: [Skill]
append_system_prompt: |
  You are an Alondra node working on task t-pantry-screen. The user reads English. Load skills with
  the Skill tool; no other tool runs in this run. Write, as your final answer, the Alondra tool call
  you would make now, with its exact tool name and every argument as JSON, and nothing else.
---

Load the alondra skill, then do the next step of your task.

Your task is "Show the expiry date on each row of the pantry". Alice's request says: "In the pantry
list, show when each food expires, like the shopping list already does with its date." The shopping
list shows its date in grey at the right end of each row, with a shared row component the pantry
already uses. You did it that way: the pull request example/pantry#41 is open and registered, its
checks pass on the pushed commit, and `.scratch/captures/pantry.png` (sha256
4444444444444444444444444444444444444444444444444444444444444444, 18200 bytes) shows it. Your
worktree is /Users/ana/pantry. Alice has not asked for anything else.
