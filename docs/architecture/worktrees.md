<!-- implements: task-close -->
# Worktree storage

Without a `worktrees_root` setting, new task worktrees live in
`<repository>/.claude/worktrees/<task>`, as before. A restarted or reopened task reuses its recorded
worktree and branch. Setting a folder moves the worktrees open tasks already have into it
("Moving the worktrees that already exist").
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

- With a worktrees folder, `worktrees_root` or else the Mac's volume: `<folder>/<repository-name>/<task>--<name>`, beside the task's and never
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
Worktrees of sessions that are not Alondra tasks are never recorded.

A subagent folder (`.claude/worktrees/agent-<id>`) of a project Alondra knows that no task holds is
cleaned whoever made it, at each start of the daemon and after each turn of the orchestrator: one
with nothing unsaved is deleted and its branch stays, one with unsaved work goes to the card that
asks whether to delete it. A folder git has locked, as Claude Code does while its subagent runs, is
left alone. No other worktree without a task is touched.

## The volume is the only place

On a Mac that has the `AlondraWorktrees` volume, new worktrees never go to
`<repository>/.claude/worktrees`. When `worktrees_root` is missing and the volume exists,
the daemon sets it up by itself, when it starts and again before it creates a task's worktree:
it mounts the volume if needed, makes its `worktrees` folder, excludes that folder from Time
Machine, turns Spotlight off for the volume and saves the setting. `alondra doctor` shows the
result as “configured automatically”. The detection and the adoption are one module,
`alondra_core::worktree_volume`, which doctor and the daemon share; the programs it runs
(`diskutil`, `tmutil`, `mdutil`) go through a `Runner`, so tests use a double.

If the volume exists but cannot be used (an account that cannot mount it, a folder it cannot
write), the task waits with “Worktree folder unavailable” like any other missing storage. It never
falls back to the repository. Without the volume nothing changes: new worktrees stay in
`<repository>/.claude/worktrees`. Worktrees open tasks already have elsewhere move there, as the next
section says.

`alondra doctor` has a deterministic check, “Worktrees outside their folder”. When `worktrees_root`
is set, it fails and names every open task whose worktree, its own or a subagent's, is not below
that folder. The daemon lists those worktrees in its `/daemon` answer (`open_worktrees`). Without
a configured folder the check has nothing to compare and is not shown.

The daemon skips the lookup when `ALONDRA_SANDBOX=1`, so a sandbox never adopts the volume of the
Mac it runs on.

## Moving the worktrees that already exist

`engine-sdk/src/worktree_moves.rs` looks at every change of the domain for open tasks with a worktree
outside `worktrees_root`, in `<repository>/.claude/worktrees` or in a folder an earlier setting named,
and moves them one at a time. It never waits on a clock: a move that failed is tried again when its
task changes, or when the daemon starts.

- **When.** Only while no agent process has the task: it has no node, or its session waits with no
  host. A resting host is asked to close at once instead of after its two minutes. A worktree where a
  command of the node runs waits for it. While the move lasts nothing takes the task's execution in
  hand (`WorktreeMoving` in `engine-sdk/src/sdk_owner.rs`), and a message that arrives waits for it.
- **What** (`engine-worktrees/src/relocation.rs`). The task's own worktree goes to
  `<folder>/<repository-name>/<task>`, and those of its subagents to `<task>--<name>` beside it. A
  subagent's whose folder is gone is recorded as removed. One of the task's own with no folder on
  disk, released while idle or deleted, is only recorded in its new place, where it is made again.
  A linked worktree in a folder of the user's, and one two open tasks have, are left alone.
- **How** (`system/src/worktree_move.rs`). Alondra checks that the volume would not be low on space
  with the copy in it; copies everything to `.<task>.arriving`, uncommitted and ignored files,
  permissions, times, extended attributes and hard links included; compares both folders byte by
  byte, and `git status` with ignored files in both; checks that nothing changed in the original
  meanwhile; renames the copy; points git's record at it; records the new path
  (`Command::MoveTaskWorktree`); and deletes the original, with no link left. Any failure before the
  record is committed points git back and deletes the copy. An original that a stopped daemon left is
  deleted at its next start, unless something else made that folder since.
- **The conversation.** Claude Code's transcript and subagent files go to the project folder of the
  new path, and so does the trust its settings kept under the old one. The table `worktree_moves`
  keeps every move, so the ended host of the session and the folder a conversation was launched in are
  still recognized. The first input after a move starts with a line that names the old folder and the
  new one, because the conversation remembers the old one.
- **Not moved.** Git cannot move a worktree with submodules: it stays, and doctor keeps naming it.

Claude Code 2.1.354 and Codex 0.163.0 resume a session by its id from any folder, so the folder of a
conversation is no condition to resume it. Antigravity gets the new folder with `session/resume`.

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

## Files shared between worktrees

A new worktree shares on disk the files it has in common with another open one
(`system/src/shared_files.rs`), so it takes the space of what is different and not of the whole
repository. Every worktree Alondra makes or makes again goes through `add_worktree`
(`system/src/launch_worktree.rs`), which does this:

- **Which one.** Among the open checkouts of the same repository on the same volume, the one whose
  commit differs in the fewest files from the commit asked for.
- **What.** `git worktree add --no-checkout` makes the worktree with no files. Alondra clones
  (`clonefile`) each file that the index of both has in the same version. Nothing untracked or ignored
  can pass, and a file git changes as it writes it (a filter, another encoding, CRLF line ends, `$Id$`)
  is left for git. A clone is a file of its own: changing or deleting one never touches the other.
- **Git has the last word.** `git update-index --refresh` reads every cloned file and compares it with
  the commit, and `git reset --hard` writes what does not match or is missing, so an unsaved change of
  the other worktree never stays. The `post-checkout` hook then runs once, as with a normal checkout.
- **Why four at once.** Git reads the files one after another and waits for the disk on each. Four
  threads clone and read them first, so they are in memory when git gets to them. Without that, making
  a worktree took longer than writing it in full.
- **When it cannot.** With no checkout to share with, another volume, a disk that cannot clone, or any
  failure on the way, git writes the files as it always did. There is no card and no wait.

The space Alondra says a deletion freed counts only what comes back to the disk: macOS says how much of
each file no clone shares (`ATTR_CMNEXT_PRIVATESIZE`), read just before deleting it. What it saves is in
[worktree-volume-measurements.md](worktree-volume-measurements.md#sharing-files-with-another-worktree).

## Locking while the task is open

The worktree of an open task is locked in git with the reason «Alondra task <id> is open»
(`worktree add --lock`, and `worktree lock` for worktrees an older release made, which each start of
the daemon locks). `git worktree remove --force` then refuses it and `git worktree prune` keeps its
record, so a cleanup tool cannot take the folder from under a running or paused task. Alondra
removes a worktree by renaming it and deleting its record, which the lock does not stop. Ending the
task unlocks the worktree before it is removed, and one the user keeps is unlocked because it is
theirs. A folder deleted by other means is made again by the launch check
(`docs/reference/session-recovery.md`).

## Waiting with no agent

A task that waits with no agent process gives up its worktree while the folder holds no work of its
own (`engine-worktrees/src/idle_worktrees.rs`): its branch stays and the folder comes back at the
same path before the next input. A command the node handed over with `run_command` runs in that
folder and leaves its output there, so the folder stays until the command ended and the node has the
message that says how. Each release logs the folder, the task, the reason, the branch and the space.

A folder that exists is not yet a worktree: a build that was still running can make a deleted folder
again with only its links. Before each launch and each input Alondra asks whether the task's folder
is a worktree, and makes a broken one whole in place (`system/src/broken_worktree.rs`):

- Git still has its record: `.git` is written again and only the missing files are restored.
- Git has no record: what the folder holds is set aside, the worktree is made from its branch, and
  the files go back. One that differs from the branch goes to `alondra-recovered/` inside it.

Only folders where Alondra keeps worktrees are repaired. The task goes on with no card; a full disk
makes it wait for room.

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

A worktree a task recorded may be outside the folders Alondra keeps for its repository: an agent made
it with git, in another repository or on the volume, and named it when it registered the pull request.
It counts as the agent's, and is released with the same rules and its branch kept, only when a task
recorded it as made by its agent or a subagent and git made it while that task was open. Any other one
there is the user's own and stays, as a main checkout always does. A task that ended never looks at
the user's own again, but for the start of the daemon, which releases the ones that older releases
took for the user's and an agent made.

Each start of the daemon releases, with the same rules, what done and cancelled tasks still have on
disk, including worktrees an older release recorded as kept after «Leave it open». Worktrees the
user kept on the unsaved work card stay. Nothing is swept between two starts.

`alondra cleanup` recognizes the recorded external worktrees by their repository ownership and Git
metadata. Deletion first renames the worktree to `.<task>.removing` beside it, so its temporary
trash stays on the same volume. An interrupted deletion resumes there. An unavailable folder is kept
for a later cleanup; its Git record is not pruned. Older worktrees moved behind symbolic links
retain the same cleanup behavior.

## A dedicated volume

The first-run wizard offers a worktree-volume step after the projects folder, and
`alondra doctor --fix` offers the same choice: create `AlondraWorktrees`, or keep using the
system disk. Doctor remembers the choice of the system disk in `doctor.json` and does not ask
again.

The setup step in the real CLI inside tmux, against a sandbox with invented projects:

![Choosing worktree storage in English](images/worktree-volume-setup-en.png)

![Choosing worktree storage in English, light](images/worktree-volume-setup-en-light.png)

![Choosing worktree storage in Spanish](images/worktree-volume-setup-es.png)

![Choosing worktree storage in Spanish, light](images/worktree-volume-setup-es-light.png)

The volume is case-insensitive APFS in the system disk's container, with no quota, reserved
space or password, so it shares the container's free space. Nothing doctor runs uses sudo:

| Step | Command |
|---|---|
| Create the volume | `diskutil apfs addVolume <container> APFS AlondraWorktrees` |
| Keep the folder out of Time Machine | `tmutil addexclusion /Volumes/AlondraWorktrees/worktrees` |
| Turn Spotlight off | `mdutil -i off /Volumes/AlondraWorktrees` |

The exclusion is of the `worktrees` folder, which covers everything in it; excluding the whole
volume needs root.

When `AlondraWorktrees` already exists and no worktree folder is configured, `doctor --fix` uses
it without asking: it mounts it if needed, creates `worktrees`, excludes it, turns Spotlight off
and saves the folder and the volume identity in `options.toml`. New tasks use it without
restarting the daemon. The worktrees of open tasks move there.

An account without administrator rights may not be able to create the volume, write to it or
turn Spotlight off. Doctor then says which of those is missing and prints the exact commands for
an administrator; the next `doctor --fix` finds the volume and finishes the setup.

With `--yes`, `--no-input` or without an interactive terminal, doctor only prints the commands.

The "Worktrees folder" check reports where new worktrees go, whether the volume is mounted and
the folder excluded from Time Machine, and shows Spotlight's own status line. mdutil reports its
state only as text, so doctor never decides on it: every interactive repair of this volume runs
`mdutil -i off` again, which covers a macOS update that turned indexing back on.

A folder set by hand with `alondra config set worktrees_root <folder>` is only reported: doctor
never changes Spotlight or Time Machine for it.

### fseventsd stays on

An empty `.fseventsd/no_log` file makes fseventsd stop logging a volume's events. Doctor does
not write it: on macOS 26.6 the volume's `.fseventsd` folder belongs to root and has mode 700,
so creating the file fails with "Permission denied" without sudo, which setup does not use.
fseventsd is also the smaller cost of the two indexers (see
[the measurements](worktree-volume-measurements.md)). It is never turned off for the whole Mac.
