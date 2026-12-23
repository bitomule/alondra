## Where task worktrees go
<!-- section: worktree-volume.placement-overview explains: worktree-volume.placement -->

A Mac may have a volume named `AlondraWorktrees` for the worktrees of tasks, the separate copies
of a repository each task works in. When the volume exists and no worktree folder is configured,
Alondra configures the volume by itself and never puts a new worktree inside the repository; if the
volume cannot be used, the task waits and says the worktree folder is unavailable. A Mac without
the volume keeps worktrees inside the repository. `alondra doctor` names every open task whose
worktree is outside the configured folder. Existing worktrees are not moved.
