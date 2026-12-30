# The merge queue

How an accepted pull request of a project whose specs Probata reads enters the default branch. The
specs under `specs/merge-queue/` are the source of truth; where this page disagrees with one, the
spec wins.

## The order pull requests enter in
<!-- section: merge-queue.queue-overview explains: merge-queue.queue, decision:a-merge-that-skips-the-update-is-validated-first, decision:a-pull-request-is-brought-up-to-date-only-to-merge -->

Once you accept a pull request, Alondra looks at what the default branch gained since its branch was made or last brought up to date. When the two clash, the pull request is brought up to date before it is merged, so what enters the default branch is a commit whose every check holds a valid result. When they do not, Alondra reads what the merge itself would leave to validate:

```mermaid
flowchart TD
    A[Accepted pull request] --> B{Does it clash with what the default branch gained?}
    B -- Yes --> C[It is brought up to date before it is merged]
    B -- No --> D{Would merging it leave anything to validate?}
    D -- "Yes, or it cannot be read" --> C
    D -- No --> E[It is merged at the head it has]
```

Merged at the head it has, its branch stays as it is, no worktree is made again and no test runs.

Two changes clash when:

- both change files of one component,
- one changes a component with a judgment that rests on a component the other changes, or
- one changes a file that says how every check runs (`specs/probata.toml` and the files its `global` names).

Two changes that do not clash can still both reach what a third component rests on. A component `orders` that depends on `billing` and `shipping` has a composition judged for the two as they are: with one pull request that changes `billing` and another that changes `shipping`, each valid alone, nobody judged it for both. So Alondra merges the pull request and the default branch in git's objects, where no branch moves, and asks Probata which checks of that tree hold no valid result. Any of them brings the pull request up to date, and what someone has to judge then goes back to its node. This is read once for each head of the pull request and of the default branch, runs no test, and takes a few seconds in a large project.

It is also brought up to date when it cannot be told that it is safe: what they change cannot be read, GitHub reports a conflict, what is left to validate at its head is not known, or it carries commits of a pull request that already merged.

A changed file belongs to the components its marks name (`implements:` in code, `spec:` in tests), before or after the change. A file without marks belongs to the component of its specs folder, or to those whose checks read it. A file `ignore` names, and a file nothing places, belong to no component and clash with nothing. All of this is read from git in the project's repository, without a worktree of the task.

The default branch can still hold a tree nobody tested whole: a test whose component neither side changed keeps its result, although code it uses did change.

What keeps Alondra from bringing a pull request up to date never lets it through:

| What happens | What Alondra does |
|---|---|
| The worktree cannot be made again, the default branch cannot be read, the update cannot be built or its push is refused | Tries again when something happens that can change the answer, and after 6 failed tries sends the pull request back to the node with the reason |
| The worktree has uncommitted changes, or is at a commit the pull request does not have | Sends it back at once and leaves the worktree as it is |
| The worktree is clean at an earlier commit of the pull request, or at one Alondra replaced | Moves it to the update and goes on |
| Bringing it up to date conflicts in files that are not derived | Sends it back with the files |
| It targets a branch other than the default one | Merges it at the head the node pushed when nothing conflicts, and sends it back when something does |

A failed try is never repeated because time passed. The next one starts when the default branch gains a commit, the checks of the pull request end, GitHub answers a request after one it did not answer, the daemon starts, or you press Retry on the task. Until then your acceptance stands, and the task says why the pull request waits and which try of the 6 failed, on the iPhone, the Mac and the terminal; there is no card and no notification. A push to its branch is no new try: it takes your acceptance away. When a task has several pull requests, each is brought up to date in the worktree that has its branch.

The daemon's log says why each pull request was brought up to date, or why it was merged without it. A pull request is brought up to date only to merge: while it waits for your review it stays as the node pushed it. Two accepted pull requests that clash enter one after the other in the order you accepted them, so the second is brought up to date with the first already in; the others are merged without waiting for each other. The order survives a restart. GitHub is asked to merge each pull request only at the head Alondra checked, so a commit pushed in between is never merged unchecked.

A project whose specs Probata does not read does not use this queue: its pull requests are merged as before.

## The tests Alondra runs itself
<!-- section: merge-queue.expired-suites-overview explains: merge-queue.expired-suites -->

When bringing a pull request up to date leaves a test without a valid result, Alondra runs it in the task's worktree without waking the node, as `alondra spec run` does: only what the ledger lacks for that commit, never the repository's whole test suite, and the tests of one pull request at a time. It runs them on the updated commit before pushing it, and pushes the branch once GitHub holds the results, so the checks the push starts do not run those tests again. The results are kept outside the branches, so nothing is committed: the pull request is merged at that same head. If they do not reach GitHub, Alondra shares them again without running the tests again, and after 6 tries the pull request goes back to the node. When a test fails or cannot be run, or the results do not reach GitHub, the updated branch is pushed all the same. A test that fails goes back with what its runner said; one that runs out of the time limit `specs/probata.toml` gives its runner goes back saying so. A run that ends without a result, as when Bazel is cut while it closes, says nothing of the code: your acceptance stands and Alondra runs what still lacks a result again, one run right after the other, and after 3 runs without a result sends the pull request back with the last reason. Code that does not compile leaves no result either, so it also goes back after 3 runs. A restart of the daemon starts the count again. A judgment or a composition that expired goes back to the node once the tests have run, naming only that. If the branch moved while a test ran, the pull request is not merged and nothing is pushed over it. A restart while a test runs runs it again. Alondra never creates a task for any of this.

## What the queue may reach
<!-- section: merge-queue.boundary-overview explains: merge-queue.boundary, boundary:merge-queue -->

The queue runs commands only in the task's own worktree and pushes only to that task's branch; what a commit changes, and what merging two commits would leave to validate, it reads with git in the project's repository, where it checks out and writes no file; the results go to the ledger, outside every branch. It rests on the branch update, on the spec reading (what a commit still owes), on the spec commands (how tests are run and shared) and on the spec engine (the settings of the project).
