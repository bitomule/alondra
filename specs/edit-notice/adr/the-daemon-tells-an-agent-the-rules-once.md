+++
title = "The daemon makes the notice of a part's rules and each host adds it after the change"
component = "edit-notice"
+++

## Context

The specs already say which rules apply to a file, but an agent only knew them if it looked for them. Probata answers that question for any file of a project it reads. Measured on this repository on 2026-12-26, it took 0.8 to 2 seconds for most files and up to 4.9 seconds with the Mac under load, and its whole answer took from 27 KB to 1.3 MB. Claude and Codex let a hook add text next to the outcome of a tool call. Antigravity's hooks add text only before a request to the model.

## Decision

The daemon reads the specs with the Probata library it already links, writes the notice, and remembers which agent got which part. Each host only says that an agent changed a file or ran a command, waits at most 3 seconds and adds the text it gets. It asks after the change, not before, so a new file counts by what it holds, and edits and shell commands go one way. The user decided on 2026-12-26 that the main agent and each subagent get the notice once per part and again after their conversation is compacted; that the rules the file names go first when not all fit; and that a notice that takes longer than 3 seconds comes with the agent's next change of that part.

## Consequences

The words of the notice live in one place for the three providers. A shell command is followed by a look at git, which adds a little time to it. When two agents run commands in the same worktree at once, a file one of them changed can be told to the other. A file that names no rule of a large part shows the first ones of its specs. Antigravity does not document when a conversation is compacted nor which subagent runs a hook, so there the notice is not repeated after a compaction.

## Confirmation

The scenarios of this component on the three hosts, a session of a real agent, and the cost and the share of steps that only look at files of the first 30 done tasks that got a notice against the tasks of the 30 days before.
