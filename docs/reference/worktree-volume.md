## Where task worktrees go
<!-- section: worktree-volume.placement-overview explains: worktree-volume.placement -->

A Mac may have a volume named `AlondraWorktrees` for the worktrees of tasks, the separate copies
of a repository each task works in. When the volume exists and no worktree folder is configured,
Alondra configures the volume by itself and never puts a new worktree inside the repository; if the
volume cannot be used, the task waits and says the worktree folder is unavailable. A Mac without
the volume keeps worktrees inside the repository. `alondra doctor` names every open task whose
worktree is outside the configured folder. Worktrees that open tasks already had elsewhere are moved
there, as the next section says.

Claude Code also makes worktrees of its own, for an isolated subagent or when an agent enters a new
worktree. In a task, the node plugin hands that to Alondra, which makes it in the same folder, beside
the task's, and records it as the task's.

## Moving the worktrees that already exist
<!-- section: worktree-volume.existing-worktrees-overview explains: worktree-volume.existing-worktrees, decision:a-worktree-moves-while-no-agent-has-it -->

When a worktree folder is configured, Alondra moves into it the worktrees of open tasks that are
still inside their repository or in an earlier folder, one at a time. A task at work is left alone
until its turn ends; then its resting agent process is closed, the worktree moves, and the next
message resumes the same conversation in the new folder. That message tells the agent, once, that
its folder changed. A message that arrives during the move waits for it to end.

A move copies everything, uncommitted and ignored files included, and compares the copy with the
original, both the files and what git says of them. Only then do git and the task point at the new
folder, and only after that is the original deleted, with no link in its place. The worktrees of
the task's subagents move too, and so do Claude Code's files of the conversation. Before copying,
Alondra checks that the volume has room. If anything fails, the original stays as it was and
Alondra tries again when something in the task changes. A linked worktree the user made in a folder
of their own is never moved.
