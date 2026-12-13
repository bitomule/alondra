# Worktree storage

Without a `worktrees_root` setting, new task worktrees live in
`<repository>/.claude/worktrees/<task>`, as before. Existing worktrees keep their location. A
restarted or reopened task reuses its recorded worktree and branch; changing the setting does
not move work or change native session history.
Tasks launched from a repository subfolder keep that working directory inside their worktree;
ownership and cleanup refer to the whole worktree.

## Choosing a folder

Create an empty folder on the volume you want to use, then run:

```sh
alondra config set worktrees_root /Volumes/Worktrees/tasks
alondra config get worktrees_root
alondra config get worktrees_volume_id
```

The daemon records both its absolute path and the volume identity in `options.toml`:

```toml
[worktrees_root]
path = "/Volumes/Worktrees/tasks"
volume_id = "00000000-0000-0000-0000-000000000001"
```

The example identity is synthetic; `config set` reads the actual identity with `diskutil`.
The folder must already exist when selected. The daemon reads changes without restarting.
`alondra config unset worktrees_root` restores the default for new tasks. Stored options that
predate this setting need no migration.

New tasks use `<folder>/<repository-name>/<task>`. Each repository folder holds an
`.alondra-repository.json` ownership record, including its original checkout and volume identity.
The daemon retains the volume identity with its worktree records on its own disk, so it can
mount an existing task's volume even after the setting changes or the volume disappears.
If another repository has the same name, its folder gets an eight-character suffix derived from
its canonical checkout path. Existing folders belonging to another checkout are never reused.

Git's common directory identifies the project and the main checkout, regardless of the task's
folder.

## Subagent worktrees

Claude Code makes a worktree for a subagent launched with `isolation: "worktree"` and for
`EnterWorktree`, by itself inside the repository (`<repository>/.claude/worktrees/<name>`). The
node plugin registers the `WorktreeCreate` and `WorktreeRemove`
[hooks](https://code.claude.com/docs/en/hooks), both run by `alondra hook`, which asks the daemon
with the node's own capability. The daemon makes the worktree and records it as the task's in the
same step, so no path has to be derived afterwards:

- With `worktrees_root`: `<folder>/<repository-name>/<task>--<name>`, beside the task's and never
  inside it, since Claude Code refuses a hook's folder that Git resolves to another checkout.
- Without it: `<repository>/.claude/worktrees/<name>`, where Claude Code puts its own.
- On branch `worktree-<name>` (a `/` in the name becomes `+`), from the remote's default branch, or
  from the node's commit when `worktree.baseRef` is `head` in Claude Code's settings. It brings the
  files `.worktreeinclude` lists and is locked like the task's own.
- With the folder unavailable the hook fails and no worktree is made anywhere else.

`WorktreeRemove` removes only a worktree of the task made this way, with Git's record and its
branch when the branch has nothing of its own to keep. One with uncommitted files or commits no
remote has stays, and the hook fails. Claude Code does not run this hook when a subagent ends, so
those worktrees stay until the task closes, also the unchanged ones.

A hook replaces Claude Code's own creation: its `worktree.symlinkDirectories` and
`worktree.sparsePaths` settings do not apply. A session Alondra did not start has no capability, so
the hook fails there and says to disable the plugin. Codex and Antigravity make no worktrees of
their own under Alondra: they work in the task's.

## Worktrees of a task

Before closing or cancelling a
task, Alondra asks each provider which worktrees the sessions of the task's conversations made
(the provider contract's `SessionWorktrees`) and records each one that still exists, is a worktree
Git lists and no task holds, so a worktree whose making the daemon missed is settled under the same
rules as the others. The engine only knows that contract. The Claude adapter answers from the notes
Claude Code keeps of each isolated subagent
(`projects/<folder>/<session>/subagents/agent-<id>.meta.json` in the Claude profile). The Codex
adapter answers with none: Codex makes worktrees only through `--worktree`, its terminal UI's
worktree tools and its desktop app, and Alondra runs it as `codex app-server`, which offers none of
them ([Codex worktree crate](https://github.com/openai/codex/tree/main/codex-rs/worktree)).
Worktrees of sessions that are not Alondra tasks are never recorded or touched.

## Availability and admission

Before creating a task worktree, Alondra checks the identity of the volume containing the
configured path. If it differs or cannot be read, Alondra runs `diskutil mount <volume-id>` and
checks again. A successful command alone does not authorize a write. Alondra never creates a
replacement mount point on the system disk. A symbolic link in the configured path is refused.

After fetching, creation validates the recorded volume again and holds the repository folder
open. Git creates the task relative to that open folder. A path disappearing or being renamed
while Git starts cannot make it recreate parent folders on the system disk.
Repository folders and ownership records are also created relative to validated directory
descriptors. Replacing a storage path cannot redirect those writes to its replacement.

When the folder is unavailable, the task waits with “Worktree folder unavailable” (“Carpeta de
worktrees no disponible” in Spanish). It raises no card and retries automatically. Scheduled
tasks keep their pending launch until the volume returns. Admission measures free space where
the worktree will be created before creating it, while retaining the Mac's own disk checks.

The task list and detail show the waiting reason in English and Spanish. These tmux captures
use invented sandbox tasks, with ANSI colors, the sandbox banner and live machine metrics omitted.

![Waiting for the worktree folder in English](images/worktree-wait-en.png)

![Waiting for the worktree folder in Spanish](images/worktree-wait-es.png)

## Locking while the task is open

The worktree of an open task is locked in git with the reason «Alondra task <id> is open»
(`worktree add --lock`, and `worktree lock` for worktrees an older release made, which each start of
the daemon locks). `git worktree remove --force` then refuses it and `git worktree prune` keeps its
record, so a cleanup tool cannot take the folder from under a running or paused task. Alondra
removes a worktree by renaming it and deleting its record, which the lock does not stop. Ending the
task unlocks the worktree before it is removed, and one the user keeps is unlocked because it is
theirs. A folder deleted by other means is made again by the launch check
(`docs/reference/session-recovery.md`).

## Closing and cleanup

Every end of a task (delivered, ended by its merge, cancelled, without an agent, or archived with a
worktree left) releases every worktree it holds (`engine-worktrees/src/ended_worktrees.rs`). One
with nothing unsaved is removed. Uncommitted files and commits no remote has count as unsaved; a
commit that is the head of a merged pull request of the task, or comes before it, counts as saved,
also after a squash merge deleted the remote branch. All the unsaved worktrees of a task go to one
card, which says what each holds and offers to discard the work or keep the worktrees. Only keeping
leaves a worktree on disk. Leaving a session open on the card of a failed close keeps the session,
not the worktrees. A task never reads as done while a worktree record is open. While a live node
cleans up after an accepted delivery, it is still first asked to settle its unsaved work itself.

A close also finds the worktrees an agent made with `git worktree add`: Alondra lists, once each,
the worktrees of every git checkout under the projects root and of the repository of every worktree
the task recorded, also one outside that root, and takes the ones whose folder is named exactly
after the task or that are on the head branch of one of its pull requests (the branch GitHub named
when Alondra read the pull request). A main checkout, a locked worktree and a worktree
of another live task are never taken.

Each start of the daemon releases, with the same rules, what done and cancelled tasks still have on
disk, including worktrees an older release recorded as kept after «Leave it open». Worktrees the
user kept on the unsaved work card stay. Nothing is swept between two starts.

`alondra cleanup` recognizes the recorded external worktrees by their repository ownership and Git
metadata. Deletion first renames the worktree to `.<task>.removing` beside it, so its temporary
trash stays on the same volume. An interrupted deletion resumes there. An unavailable folder is kept
for a later cleanup; its Git record is not pruned. Older worktrees moved behind symbolic links
retain the same cleanup behavior.

This setting does not create, format or configure a volume, change Spotlight or Time Machine,
or request administrator privileges.
