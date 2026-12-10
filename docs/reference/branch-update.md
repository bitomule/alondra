# Bringing a branch up to date with its base

How Alondra resolves by itself the conflicts that only touch derived records.

## Which conflicts Alondra resolves
<!-- section: branch-update.derived-files-overview explains: branch-update.derived-files, decision:derived-files-take-the-base-version, decision:branch-update-joins-the-ledger -->

Some files are records derived from the rest of the repository, like the spec ledger: every entry carries the fingerprints of what it checked, so a stale entry shows up again when the ledger is read. In a project whose `alondra.toml` declares `format = 2`, when a task's branch and its base both changed a ledger entry, Alondra joins the two versions with the spec engine, the task's newest fingerprint first, so neither side loses what it validated; an entry the engine cannot read on one side takes the base's version. In a project that declares `format = 1`, each entry holds a single fingerprint and cannot be joined, so a ledger entry in conflict takes the base's version, as it did before. Every other derived file takes the base's version. A file the base deleted ends deleted, and a derived file the task's own commits deleted stays deleted, even when the base changed it. Validation then lists again only what no longer holds. The derived files are the project's spec ledger and every path the base branch's `.gitattributes` marks with `alondra-derived`, for example `.checks/records/** alondra-derived`. A line added only on the task branch does not count. Alondra follows your setting to update a branch with its base: with rebase it replays the task's commits on the base and drops a commit left with no change; with merge it adds one merge commit. A branch that already merged its base once is always updated with a merge commit, because replaying its commits one by one would lose the hand-made resolutions held in that earlier merge. If any other file conflicts, the worktree has uncommitted changes or sits at another commit, or the branch moved on GitHub meanwhile, nothing is changed and the conflict goes to the node as before.

## What a node sees when it presents
<!-- section: branch-update.presented-pr-overview explains: branch-update.presented-pr -->

A node that presents a pull request whose only conflicts with its base are derived files gets its branch brought up to date instead of a conflict to resolve. The presentation is refused once with `pr_branch_updated`, naming the new head, and the node presents again at that head. If an entry holds neither side's current fingerprint there, the presentation is refused naming it to validate again, as for any delivery. A conflict in any other file is refused with `pr_conflicts`, as before.

## A pull request already in your hands
<!-- section: branch-update.delivered-pr-overview explains: branch-update.delivered-pr, decision:a-branch-update-is-recorded-before-it-is-pushed -->

When a pull request you already have, or have accepted, conflicts with its base only in derived files, Alondra brings it up to date as it does when a node presents it. If you had accepted it and nothing the branch recorded expired, it is merged at its new head without asking you again and without waking the node. In a project of format 2, when the task's fingerprint of an entry is still the current one after the join, nothing expired and the node is not woken. If something expired, the node is told only the entries to validate again. If any other file conflicts, if the pull request is stacked on another or targets a branch other than the repository's default, the node gets the conflict as before.

## A pull request whose base moved without a conflict
<!-- section: branch-update.combined-read-overview explains: branch-update.combined-read, decision:a-merge-reads-the-combined-ledger -->

CI checks a pull request against its base as the base was when CI ran. If the base moves on before the merge and nothing conflicts, Alondra reads, just before merging a pull request you accepted, or one whose request lets Alondra merge it without your review, what the base would become: it builds the combination of the pull request's head with the base's current tip in the task's own worktree, without pushing anything or moving any branch, and reads it with the spec engine. If it reads as validated, the pull request is merged as it is: its branch is not touched, CI does not run again and nobody is woken. If the combination adds something to validate, or the specs do not load there (for example a spec that cites a decision the other change deleted), Alondra brings the branch up to date following your setting to update a branch with its base and gives the pull request back to the node with only that, even when that update is settled at a later look or after a restart. An update that cannot be made at that look (fetching the base or pushing the branch fails, or git takes too long) hands nothing back: the pull request waits, and the failure counts toward the same card as a reading that fails. An update planned but never pushed before a restart is dropped, and the combination is read again before another one. What the base already lists to validate is its own debt and never holds a pull request back. Each pair of head and base tip is read once; a restart costs one more reading, and a base that cannot be fetched leaves the pull request unmerged until the next look. A pull request whose head already contains the base's tip is not read again, and a repository without specs, a stacked pull request, one that targets a branch other than the default or one whose task has no worktree of its own merges as before. If the reading keeps failing (the base cannot be fetched from the task's worktree, for example), you get one card after the same wait Alondra gives GitHub's own failures, and it goes away once a reading works. A combination git reports in conflict when GitHub reported none goes on to GitHub's merge, which decides it. If the branch, once brought up to date, owes nothing, it is merged there without a message. A ledger entry can only expire in a combination when both sides changed its inputs; both then recorded it and git reports a conflict, which goes the way it went before. The seconds between that last reading and GitHub's merge are not covered.

## How an update is remembered
<!-- section: branch-update.refresh-record-overview explains: branch-update.refresh-record -->

Before pushing, Alondra records the update of the pull request (from the head it holds to the head it will push). When GitHub reports the new head, the delivery, your acceptance and the authorization to merge move to it instead of being taken away; a head nobody announced still takes them away. The record is planned, pushed, then settled or dropped, one per pull request, and survives a restart: after one, Alondra reads GitHub and either carries on from the pushed head or drops what was never pushed.

## What counts as changed after validation
<!-- section: task-flow.changes-from-the-base-overview explains: task-flow.changes-from-the-base -->

A validator delivers only what its round received. A file the branch got from its base does not count as a change after validation: the commit the implementer handed over had it as at the fork, and the new commit has it as on the base. A file the task changed, or set back to the base's text after validation, still counts.

## The ledger merge driver in each repository
<!-- section: branch-update.ledger-driver-overview explains: branch-update.ledger-driver -->

A merge you or a node run with git on this Mac joins ledger entries only when the repository registers the ledger merge driver in its git configuration, and keeps the fingerprints of both branches only in a project of format 2. When Alondra makes a worktree for a task in a repository with specs, it registers the installed `alondra` CLI as that driver if there is none or the registered program no longer exists. A driver that works, such as a development build you registered with `make ledger-merge-driver`, is left as it is. If the registration fails the task starts anyway, `alondra doctor` warns about a broken driver, and the next worktree made in that repository tries again.

## What the update may reach
<!-- section: branch-update.boundary-overview explains: branch-update.boundary -->

The update runs git only in the task's own worktree, pushes only to that task's branch, and depends on no component other than the spec engine.
