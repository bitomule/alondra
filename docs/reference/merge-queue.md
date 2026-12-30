# The merge queue

How an accepted pull request of a project whose specs Probata reads enters the default branch. The
specs under `specs/merge-queue/` are the source of truth; where this page disagrees with one, the
spec wins.

## The order pull requests enter in
<!-- section: merge-queue.queue-overview explains: merge-queue.queue, decision:an-accepted-pull-request-merges-only-up-to-date, decision:a-pull-request-is-brought-up-to-date-only-to-merge -->

Once you accept a pull request, Alondra brings it up to date with the default branch before merging it, also when it is only behind and nothing conflicts, so what enters the default branch is a commit whose every check holds a valid result. If Alondra released the task's worktree while you reviewed, it makes it again to do so; a pull request that already holds the latest default branch, with nothing left to validate, is merged without it.

What keeps Alondra from bringing a pull request up to date never lets it through:

| What happens | What Alondra does |
|---|---|
| The worktree cannot be made again, the default branch cannot be read, the update cannot be built or its push is refused | Tries again when something happens that can change the answer, and after 6 failed tries sends the pull request back to the node with the reason |
| The worktree has uncommitted changes, or is at a commit the pull request does not have | Sends it back at once and leaves the worktree as it is |
| The worktree is clean at an earlier commit of the pull request, or at one Alondra replaced | Moves it to the update and goes on |
| Bringing it up to date conflicts in files that are not derived | Sends it back with the files |
| It targets a branch other than the default one | Merges it at the head the node pushed when nothing conflicts, and sends it back when something does |

A failed try is never repeated because time passed. The next one starts when the default branch gains a commit, the checks of the pull request end, GitHub answers a request after one it did not answer, the daemon starts, or you press Retry on the task. Until then your acceptance stands, and the task says why the pull request waits and which try of the 6 failed, on the iPhone, the Mac and the terminal; there is no card and no notification. A push to its branch is no new try: it takes your acceptance away. When a task has several pull requests, each is brought up to date in the worktree that has its branch.

A pull request merged without being brought up to date has the reason in the daemon's log. A pull request is brought up to date only then: while it waits for your review it stays as the node pushed it. Two pull requests overlap when a component one changes is the same as, or depends on, a component the other changes. When several of a repository wait, Alondra makes a released worktree again to tell whether they overlap. Those that do not overlap are merged without waiting for each other; those that overlap enter in the order you accepted them, so the second is brought up to date with the first already in. The order survives a restart. GitHub is asked to merge each pull request only at the head Alondra checked, so a commit pushed in between is never merged unchecked.

A changed file belongs to the components its marks name (`implements:` in code, `spec:` in tests), before or after the change. A file without marks belongs to the component of its specs folder, or to those whose checks read it. A file `ignore` names belongs to none, and a file nothing places makes its pull request wait its turn with every other.

A project whose specs Probata does not read does not use this queue: its pull requests are merged as before.

## The tests Alondra runs itself
<!-- section: merge-queue.expired-suites-overview explains: merge-queue.expired-suites -->

When bringing a pull request up to date leaves a test without a valid result, Alondra runs it in the task's worktree without waking the node, as `alondra spec run` does: only what the ledger lacks for that commit, never the repository's whole test suite, and the tests of one pull request at a time. The results are kept outside the branches, so nothing is committed: once GitHub holds them, the pull request is merged at that same head. If they do not reach GitHub, Alondra shares them again without running the tests again, and after 6 tries the pull request goes back to the node. A test that fails goes back with what its runner said; one that runs out of the time limit `specs/probata.toml` gives its runner goes back saying so. A run that ends without a result, as when Bazel is cut while it closes, says nothing of the code: your acceptance stands and Alondra runs what still lacks a result again, one run right after the other, and after 3 runs without a result sends the pull request back with the last reason. Code that does not compile leaves no result either, so it also goes back after 3 runs. A restart of the daemon starts the count again. A judgment or a composition that expired goes back to the node once the tests have run, naming only that. If the branch moved while a test ran, the pull request is not merged and nothing is pushed over it. A restart while a test runs runs it again. Alondra never creates a task for any of this.

## What the queue may reach
<!-- section: merge-queue.boundary-overview explains: merge-queue.boundary, boundary:merge-queue -->

The queue runs commands and git only in the task's own worktree and pushes only to that task's branch; the results go to the ledger, outside every branch. It rests on the branch update, on the spec reading (what a commit still owes), on the spec commands (how tests are run and shared) and on the spec engine (the settings of the project).
