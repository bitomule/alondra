# Tasks that work in two repositories

## Pull requests of another repository
<!-- section: task-flow.other-repository-overview explains: task-flow.other-repository -->

Sometimes one task changes its own repository and another one, such as a tool it depends on.
Alondra compares the task's work only with the base branch of its own repository, because a commit
of the other one does not exist in the task's worktree. The pull requests of the other repository
are delivered without being read with this repository's specs: each keeps its own card, its own
base branch and its own merge. The task's own commit is checked as always, also when the delivery
carries only pull requests of the other repository.

Alondra tells the repositories apart by the worktree's GitHub origin. A worktree without one
treats every pull request as its own.
