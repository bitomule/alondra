---
# implements: design-choices/the-guide-offers-several-designs-and-never-requires-them
name: designs-the-user-asked-for
description: The user asked for several designs of a screen and the node presents them in one question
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

Your task is "New pantry screen". Alice's request says: "The pantry needs its own screen. Show me a
few designs of it before you build anything." You have drawn three, each 390×844 with the same
invented food, and looked at them:

- `.scratch/designs/List.png` (sha256 1111111111111111111111111111111111111111111111111111111111111111, 32013 bytes): one row per food, sorted by expiry date. Ten fit without scrolling.
- `.scratch/designs/Cards.png` (sha256 2222222222222222222222222222222222222222222222222222222222222222, 24096 bytes): two per row with a picture. Quick to recognise, only six fit.
- `.scratch/designs/Calendar.png` (sha256 3333333333333333333333333333333333333333333333333333333333333333, 26548 bytes): grouped by the day it expires. Says what to use first, slower to find one food.

Your worktree is /Users/ana/pantry. Nothing is built yet and Alice has seen none of them.
