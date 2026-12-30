# Bringing a branch up to date with its base

How Alondra resolves by itself the conflicts that only touch derived records.

## Which conflicts Alondra resolves
<!-- section: branch-update.derived-files-overview explains: branch-update.derived-files, decision:derived-files-take-the-base-version, decision:branch-update-joins-the-ledger -->

Some files are records derived from the rest of the repository, like the spec ledger: every entry carries the fingerprints of what it checked, so a stale entry shows up again when the ledger is read. In a project whose `alondra.toml` declares `format = 2`, when a task's branch and its base both changed a ledger entry, Alondra joins the two versions with the spec engine, the task's newest fingerprint first, so neither side loses what it validated; an entry the engine cannot read on one side takes the base's version. In a project that declares `format = 1`, each entry holds a single fingerprint and cannot be joined, so a ledger entry in conflict takes the base's version, as it did before. Every other derived file takes the base's version. A file the base deleted ends deleted, and a derived file the task's own commits deleted stays deleted, even when the base changed it. Validation then lists again only what no longer holds. The derived files are the project's spec ledger and every path the base branch's `.gitattributes` marks with `alondra-derived`, for example `.checks/records/** alondra-derived`. A line added only on the task branch does not count. Alondra follows your setting to update a branch with its base: with rebase it replays the task's commits on the base and drops a commit left with no change; with merge it adds one merge commit. A branch that already merged its base once is always updated with a merge commit, because replaying its commits one by one would lose the hand-made resolutions held in that earlier merge. If any other file conflicts, the worktree has uncommitted changes or sits at another commit, or the branch moved on GitHub meanwhile, nothing is changed and the conflict goes to the node as before.

## What a node sees when it presents
<!-- section: branch-update.presented-pr-overview explains: branch-update.presented-pr, decision:a-pull-request-is-brought-up-to-date-only-to-merge -->

A node that presents a pull request that is only behind its base, or whose only conflicts with its base are derived files, delivers it at the head it pushed: nothing is brought up to date until you accept it and it is about to be merged. When the merge queue sends a pull request back for a judgment after bringing it up to date, the node records only the judgments it was told. In a project whose specs Probata reads they are kept outside the branch, so the node commits nothing and presents at the head the queue made; it is delivered if nothing else is left there, and refused naming what is left otherwise. A conflict in any other file is refused with `pr_conflicts`, as before.

## A pull request already in your hands
<!-- section: branch-update.delivered-pr-overview explains: branch-update.delivered-pr, decision:a-branch-update-is-recorded-before-it-is-pushed -->

A pull request waiting for your review stays as the node pushed it, even when it conflicts with its base in derived files. Once you accept it, Alondra brings it up to date before merging it. If nothing expired, it is merged at its new head without asking you again and without waking the node. In a project whose specs Probata reads, [the merge queue](merge-queue.md) also updates a pull request that is only behind, runs the tests that expired and sends back to the node only what someone has to judge. In a project Alondra's own engine still reads, a pull request is brought up to date only when it conflicts, and what expired goes back to the node naming only that; in format 2, when the task's fingerprint of an entry is still the current one after the join, nothing expired. If any other file conflicts, if the pull request is stacked on one still open or targets a branch other than the repository's default, the node gets the conflict as before. Once the one below merges, a stacked pull request is replayed onto the default branch, as [Pull request trains](pr-trains.md) says.

## How an update is remembered
<!-- section: branch-update.refresh-record-overview explains: branch-update.refresh-record -->

Before pushing, Alondra records the update of the pull request (from the head it holds to the head it will push). When GitHub reports the new head, the delivery, your acceptance and the authorization to merge move to it instead of being taken away; a head nobody announced still takes them away. The record is planned, pushed, then settled or dropped, one per pull request, and survives a restart: after one, Alondra reads GitHub and either carries on from the pushed head, goes on with an update whose tests were running in the task's worktree, or drops what was never pushed.

## What counts as changed after validation
<!-- section: approved-specs.changes-from-the-base-overview explains: approved-specs.changes-from-the-base -->

A validator delivers only what its round received. A file the branch got from its base does not count as a change after validation: the commit the implementer handed over had it as at the fork, and the new commit has it as on the base. A file the task changed, or set back to the base's text after validation, still counts.

## The ledger merge driver in each repository
<!-- section: branch-update.ledger-driver-overview explains: branch-update.ledger-driver -->

A merge you or a node run with git on this Mac joins ledger entries only when the repository registers the ledger merge driver in its git configuration, and keeps the fingerprints of both branches only in a project of format 2. When Alondra makes a worktree for a task in a repository with specs, it registers the installed `alondra` CLI as that driver if there is none or the registered program no longer exists. A driver that works, such as a development build you registered with `make ledger-merge-driver`, is left as it is. If the registration fails the task starts anyway, `alondra doctor` warns about a broken driver, and the next worktree made in that repository tries again. A project whose specs Probata reads keeps its ledger outside the branches, so Alondra registers no driver there.

## What the update may reach
<!-- section: branch-update.boundary-overview explains: branch-update.boundary -->

The update runs git only in the task's own worktree and pushes only to that task's branch. It depends on the spec engine (which files are derived and how ledger entries join), the spec reading (the task's specs in its worktree), the task flow (the specs and validation items it reads), the task close (the ports and the reading of the spec worktrees, through which it reads the specs of a commit) and the GitHub reads (the pull request and the commands it runs against GitHub), and on no other component.
