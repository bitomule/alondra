# Disk footprint of checkouts

What keeps a checkout of this repository, and the worktree of a task, small on disk. The specs
under `specs/` are the source of truth; where this page disagrees with one, the spec wins.

## Apple test snapshots keep one variant
<!-- section: legacy.apple-test-snapshots-overview explains: legacy.apple-test-snapshots, decision:apple-test-snapshots-have-one-variant -->

The Apple snapshot tests record one reference image per component and one per full view, in
English, light appearance and default text size, named `<test>.light.png`. A check over the
tracked images under the iPhone, Mac and Mermaid snapshot folders fails on any other name and says
why. Dark mode, Spanish and larger text are covered by the localization and accessibility tests
and by the captures a pull request shows: those stay light and dark in every changed language, are
made for the pull request description and are never committed as test references.

## Cargo stays out of the checkout
<!-- section: legacy.cargo-target-overview explains: legacy.cargo-target, decision:cargo-builds-stay-out-of-worktrees -->

The repository's committed Claude Code settings refuse, before it runs, any cargo command that
compiles, and point to the Bazel target instead. After every shell command they remove a cargo
`target` folder that git does not track beside a tracked `Cargo.toml`, and tell the agent how much
space was freed. Cargo commands that only read the workspace still run.

## Releasing the worktree of a task that waits
<!-- section: task-close.idle-worktree-release-overview explains: task-close.idle-worktree-release, decision:an-idle-task-keeps-no-clean-worktree -->

When Alondra closes the agent process of a task that stays open (a resting process while the task
waits for the user, a pause for memory, a pause by the user, a return to the queue), it removes the
task's worktree folder if everything in it is committed and pushed. The branch stays and the
worktree's record reads "released while idle". Before the next launch the folder is recreated at the
same path from the branch, and the session resumes there. A worktree with uncommitted or untracked
files, or commits no remote has, stays as it is. A task that ends while released has nothing to
remove.
