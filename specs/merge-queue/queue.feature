@spec:merge-queue.queue
@decision:a-merge-that-skips-the-update-is-validated-first
@decision:branch-update/a-pull-request-is-brought-up-to-date-only-to-merge @bazel
Feature: Accepted pull requests enter the default branch through Alondra's queue
  Once the user accepts a pull request, Alondra looks at what the default branch gained since the
  branch of the pull request was made or last brought up to date. When the two clash, the pull
  request is brought up to date before it is merged, so the commit that enters the default branch is
  one whose every check holds a valid result. When they do not, Alondra reads what the merge itself
  would leave to validate, from the files the pull request and the default branch give together. When
  it leaves nothing, the pull request is merged at the head it has, which its delivery or its last
  update left with nothing to validate: its branch stays as it is, no worktree is made again and no
  test runs. When it leaves something, such as the run of every test when the two cross, or a judgment
  that reads a file each of them changed, the pull request is brought up to date as if they clashed.
  Two changes clash when both change files of one component, or when one changes a component with a
  judgment that rests on a component the other changes. A changed file belongs to the components its
  marks name, before or after the change; a file without marks belongs to the component of its specs
  folder or to those whose checks read it. A file nothing places belongs to no component, so it
  clashes with nothing. A file that says how every check runs clashes with every change. What the
  two change and what their merge leaves to validate are read from git, without a worktree and without
  running a test, and what cannot be read counts as a reason to bring the pull request up to date. What
  a merge leaves is read once for each head of the pull request and of the default branch.
  A pull request GitHub reports in conflict, one whose head is not known to have nothing left to
  validate and one that carries commits of another that already merged are never merged this way.
  Two accepted pull requests that clash enter one after the other in the order the user accepted
  them, so the second is brought up to date with the first already in; the others are merged without
  waiting for each other, also while the tests of one of them run.
  To bring a pull request up to date, a worktree Alondra released while the task waited is made again,
  on the branch it was on. The worktree used is the one of the task that has the branch of the pull
  request. What keeps Alondra from bringing up to date a pull request that has to be never lets it
  through: after a worktree that cannot be made again, a default branch that cannot be read, an
  update that cannot be built or a refused push, it is tried again only when something happens that
  can change the answer, never because time passed: the default branch gains a commit, the checks of
  the pull request end, GitHub answers again after a request it did not answer, the daemon starts or
  the user presses Retry. The task shows meanwhile why it waits. After 6 failed tries the pull
  request goes back to the node with the reason. A worktree with uncommitted
  changes or at a commit the pull request does not hold sends it back at once, and stays as it is.
  A pull request that targets a branch other than the default one, and carries nothing that merged
  into it, is merged at the head the node pushed when nothing conflicts, and goes back when
  something does. The head Alondra's own
  update left is read only in the task's own worktree, never in another checkout of the repository:
  when what it lacks is already known from the delivery, nothing is read again, and otherwise a
  released worktree is made again to read it. One stacked on another
  waits for the one below to merge, as "task-flow.stacked-delivery" says, and is then replayed, as
  "branch-update.stacked-pr" says. GitHub is asked to
  merge each pull request only at the exact head Alondra checked. A project whose specs Probata
  does not read is merged as before this queue. The daemon's log says why each pull request was
  brought up to date, or why it was merged without it.

  Background:
    Given a project whose "alondra.toml" has "engine = 'probata'" in "[specs]"
    And its default branch is "main"
    And it has the components "billing", "shipping" and "invoices", where "invoices" depends on "billing"
    And every pull request and every commit "main" gains change only files of "billing", unless the scenario says otherwise
    And merging a pull request into "main" leaves nothing to validate, unless the scenario says otherwise

  @id:behind-is-brought-up-to-date-before-merging
  Scenario: An accepted pull request that clashes with what main gained is brought up to date before it is merged
    Given task "t1" delivered pull request 7, which changes only files of "billing", and the user accepted it
    And "main" gained a commit that changes another file of "billing" after the branch of pull request 7 was made
    And every check holds a valid result, shared with "origin", on the updated branch
    When Alondra looks at pull request 7 to merge it
    Then the branch of pull request 7 is at a new head that holds the head of "main"
    And pull request 7 is merged at that new head
    And no test ran, the node got no message and the user got no card

  Scenario: An accepted pull request that does not clash with what main gained is merged at the head the node pushed
    Given task "t1" delivered pull request 7 at head "N" with nothing left to validate, it changes only files of "billing", and the user accepted it
    And Alondra released the task's worktree while the task waited
    And "main" gained a commit that changes only files of "shipping" after the branch of pull request 7 was made
    When Alondra looks at pull request 7 to merge it
    Then pull request 7 is merged at head "N"
    And no branch update is recorded for it and the task's worktree stays released
    And no test ran, the node got no message and the user got no card

  Scenario: An accepted pull request that does not clash with main is brought up to date when merging it would leave something to validate
    Given a component "orders" that depends on "billing" and "shipping", with the judgment "orders/checkout/paid-and-sent [agent]" that reads a file of each
    And task "t1" delivered pull request 7 at head "N" with nothing left to validate, it changes only files of "billing", and the user accepted it
    And "main" gained a commit that changes only files of "shipping" after the branch of pull request 7 was made
    And the judgment holds a valid result at "N" and at the head of "main", and none for the two changes together
    When Alondra looks at pull request 7 to merge it
    Then the branch of pull request 7 is at a new head "H" that holds the head of "main"
    And pull request 7 is not merged, neither at "N" nor at "H"
    And the node is told to validate exactly "orders/checkout/paid-and-sent [agent]" again at "H"

  Scenario Outline: What a merge would leave to validate is read without running a test or checking anything out
    Given a component "orders" that depends on "billing" and "shipping"
    And two commits "A" and "B" from the same commit, where <sides>
    And the complete run of the tests is green at "A" and at "B"
    And <together>
    When Alondra reads what merging "A" and "B" would leave to validate
    Then it answers <answer>
    And no test ran, and the repository has the same branches, worktrees, uncommitted files and checked out commit as before

    Examples:
      | sides                                                      | together                                                                  | answer                   |
      | "A" changes only files of "billing" and "B" of "shipping"  | the two changes together have no run                                      | that nothing is left     |
      | both change files of "orders"                              | the two changes together have no run                                      | exactly "complete"       |
      | both change files of "orders"                              | the complete run is green for the two changes together                    | that nothing is left     |
      | "A" changes only files of "billing" and "B" of "shipping"  | "A" and "B" also change the same line of "README.md" to different texts   | that it cannot be read   |

  Scenario: What a merge would leave to validate is read once while neither side moves
    Given task "t1" delivered pull request 7 at head "N" with nothing left to validate, it changes only files of "billing", and the user accepted it
    And "main" gained a commit that changes only files of "shipping" after the branch of pull request 7 was made
    And a check GitHub requires of pull request 7 has not ended
    When Alondra looks at pull request 7 to merge it 3 times
    Then it read what merging pull request 7 into "main" would leave to validate once
    And pull request 7 is merged at head "N" when that check passes, without reading it again

  Scenario Outline: What pull request 7 and main change decides whether it is brought up to date
    Given task "t1" delivered pull request 7 at head "N" with nothing left to validate, it changes only <pull request>, and the user accepted it
    And "main" gained a commit that changes only <main> after the branch of pull request 7 was made
    And every check holds a valid result, shared with "origin", on the updated branch
    When Alondra looks at pull request 7 to merge it
    Then pull request 7 is merged at <head>

    Examples:
      | pull request                                            | main                                       | head                                    |
      | files of "billing"                                      | "tools/report.py", which nothing places    | head "N"                                |
      | "tools/report.py", which nothing places                 | files of "billing"                         | head "N"                                |
      | "tools/report.py", which nothing places                 | another line of "tools/report.py"          | head "N"                                |
      | files of "invoices", which holds no judgment            | files of "billing"                         | head "N"                                |
      | files of "invoices", with a judgment on "billing" rules | files of "billing"                         | a new head that holds the head of "main" |
      | files of "billing"                                      | "specs/probata.toml"                       | a new head that holds the head of "main" |
      | "specs/probata.toml"                                    | files of "shipping"                        | a new head that holds the head of "main" |

  Scenario Outline: A pull request that shares no component with main is still brought up to date when it cannot be told it is safe
    Given task "t1" delivered pull request 7 at head "N", it changes only files of "shipping", and the user accepted it
    And pull request 7 is behind "main"
    And <doubt>
    And every check holds a valid result, shared with "origin", on the updated branch
    When Alondra looks at pull request 7 to merge it
    Then pull request 7 is merged at a new head that holds the head of "main"

    Examples:
      | doubt                                                                             |
      | the specs at the head of "main" cannot be read                                    |
      | what merging it into "main" would leave to validate cannot be read                |
      | what is left to validate at "N" is not known                                      |
      | GitHub reports that pull request 7 conflicts with "main" only in derived files    |
      | it carries the commits of pull request 6, which merged into "main" as one commit  |

  Scenario Outline: A pull request already brought up to date is looked at against only what main gained after that
    Given Alondra brought the accepted pull request 7 up to date at head "H", where every test passed and every result reached "origin"
    And while they ran "main" gained a commit that changes only files of <component>
    And every check holds a valid result, shared with "origin", on any later updated branch
    When Alondra looks at pull request 7 to merge it
    Then pull request 7 is merged at <head>

    Examples:
      | component  | head                                               |
      | "shipping" | "H"                                                |
      | "billing"  | a head after "H" that holds the new head of "main" |

  Scenario: An accepted pull request that clashes with main is brought up to date although its worktree was released
    Given task "t1" delivered pull request 7 at head "N", the user accepted it, and Alondra released the task's worktree while the task waited
    And pull request 7 is behind "main" and GitHub reports no conflict between them
    And the test "billing/refund-in-part [unit]" holds no result on the updated branch and passes there
    When Alondra looks at pull request 7 to merge it
    Then the task's worktree exists again at the same path, on the branch it was on
    And "billing/refund-in-part [unit]" ran there at a new head that holds the head of "main"
    And pull request 7 is merged at that new head only after that test passed
    And the node got no message about the merge and the user got no card

  @id:up-to-date-is-merged-as-is
  Scenario: An accepted pull request that already holds the head of the default branch is merged at its head
    Given task "t1" delivered pull request 7 whose branch holds the head of "main", and the user accepted it
    When Alondra looks at pull request 7 to merge it
    Then pull request 7 is merged at the head the node pushed
    And no branch update is recorded for it

  Scenario: An accepted pull request that already holds the default branch is merged with its worktree released
    Given task "t1" delivered pull request 7 at head "N", which holds the head of "main", with nothing left to validate
    And Alondra released the task's worktree while the task waited
    And pull request 7 is the only one of its repository the user accepted
    When Alondra looks at pull request 7 to merge it
    Then pull request 7 is merged at head "N"
    And the task's worktree stays released
    And no branch update is recorded for it

  Scenario Outline: An accepted pull request whose worktree holds work it does not have goes back to the node
    Given task "t1" delivered pull request 7 at head "N", and the user accepted it
    And pull request 7 is behind "main" and GitHub reports no conflict between them
    And <worktree>
    When Alondra looks at pull request 7 to merge it
    Then pull request 7 is not merged and its remote branch stays at "N"
    And the node is told once that pull request 7 could not be brought up to date with "main" because <reason>
    And the task's worktree holds the same commit and the same uncommitted changes as before

    Examples:
      | worktree                                                                        | reason                                          |
      | the task's worktree has uncommitted changes                                     | the worktree has uncommitted changes            |
      | the task's worktree is clean at a commit that the branch of "N" does not hold   | the worktree is not at the pull request's head  |
      | the released worktree is made again at a commit the branch of "N" does not hold | the worktree is not at the pull request's head  |

  Scenario Outline: A clean worktree with nothing of its own is moved to the head of the pull request
    Given task "t1" delivered pull request 7 at head "N", and the user accepted it
    And pull request 7 is behind "main" and GitHub reports no conflict between them
    And the task's worktree is clean at <commit>
    And every check holds a valid result, shared with "origin", on the updated branch
    When Alondra looks at pull request 7 to merge it
    Then pull request 7 is merged at a new head that holds the head of "main"
    And the task's worktree is at that new head
    And the node got no message about the merge

    Examples:
      | commit                                                               |
      | an earlier commit of the branch of "N"                               |
      | the commit Alondra replaced with "N" when the one below 7 was merged |

  Scenario: Each pull request of a task is brought up to date in the worktree that has its branch
    Given task "t1" delivered pull request 7 from the branch "refunds" of its first worktree and pull request 9 from the branch "labels" of its second one
    And the user accepted only pull request 9, which is behind "main" and conflicts with nothing
    And every check holds a valid result, shared with "origin", on the updated branch
    When Alondra looks at pull request 9 to merge it
    Then pull request 9 is merged at a new head that holds the head of "main"
    And the second worktree is at that new head
    And the first worktree stays at the commit it was at, on the branch "refunds"
    And the node got no message that pull request 9 could not be brought up to date

  Scenario Outline: What keeps failing to bring an accepted pull request up to date sends it back after 6 tries
    Given task "t1" delivered pull request 7 at head "N", and the user accepted it
    And pull request 7 is behind "main" and GitHub reports no conflict between them
    And <failure> every time
    When Alondra has tried to bring pull request 7 up to date 5 times, each after "main" gained a commit
    Then pull request 7 is open at "N", its acceptance stands and the node got no message
    And after the sixth time pull request 7 is not merged and no update of it is left to finish
    And the node is told once that pull request 7 could not be brought up to date with "main" after 6 tries and that <reason>

    Examples:
      | failure                                                           | reason                                       |
      | the released worktree cannot be made again                        | the task has no worktree of its own          |
      | the task has no worktree and Alondra did not release it           | the task has no worktree of its own          |
      | the fetch of "main" fails with "could not read from remote"       | git said "could not read from remote"        |
      | building the update takes longer than 5 minutes                   | planning the update did not finish           |
      | "origin" refuses the push of the updated branch with "denied"     | git said "denied"                            |

  Scenario Outline: A failed try to bring an accepted pull request up to date is repeated when something happens
    Given task "t1" delivered pull request 7 at head "N", and the user accepted it
    And pull request 7 is behind "main" and the first try to bring it up to date failed
    When <event>
    Then Alondra tries once more to bring pull request 7 up to date

    Examples:
      | event                                                           |
      | "main" gains a commit                                           |
      | the checks of pull request 7 end                                |
      | GitHub answers a request after one it did not answer            |
      | the daemon starts again                                         |
      | the user presses Retry on the task                              |

  Scenario: A failed try to bring an accepted pull request up to date is not repeated because time passed
    Given task "t1" delivered pull request 7 at head "N", and the user accepted it
    And pull request 7 is behind "main" and the first try to bring it up to date failed
    When 24 hours pass and nothing else happens
    Then Alondra tried to bring pull request 7 up to date exactly once
    And its acceptance stands and the node got no message

  Scenario: A task whose accepted pull request could not be brought up to date says why and offers to try again
    Given the user accepted pull request 7 of task "t1", and 2 tries to bring it up to date with "main" failed, the last one because git said "could not read from remote"
    When the user opens task "t1" on the iPhone, the Mac or the terminal
    Then the task says that pull request 7 could not be brought up to date with "main", that it was try 2 of 6 and that git said "could not read from remote"
    And it offers the button Retry
    And the user got no card and no notification about it

  Scenario: A failure that passes lets the pull request merge without the node
    Given task "t1" delivered pull request 7 at head "N", and the user accepted it
    And pull request 7 is behind "main" and the fetch of "main" fails the first 5 times
    And every check holds a valid result, shared with "origin", on the updated branch
    When Alondra tries to bring pull request 7 up to date a sixth time
    Then pull request 7 is merged at a new head that holds the head of "main"
    And the node got no message about the merge and the user got no card

  Scenario: A conflict that only appears when the commits are replayed goes back to the node
    Given task "t1" delivered pull request 7 at head "N", and the user accepted it
    And GitHub reports no conflict between pull request 7 and "main"
    And replaying the commits of pull request 7 on "main" conflicts in "src/refund.rs"
    When Alondra looks at pull request 7 to merge it
    Then pull request 7 is not merged and its remote branch stays at "N"
    And the node is told that pull request 7 conflicts with "main" in "src/refund.rs" and how to update the branch

  @id:other-branch-merges-as-pushed
  Scenario: An accepted pull request into another branch that conflicts with nothing is merged as the node pushed it
    Given task "t1" delivered pull request 7 at head "N", which targets the branch "release" and carries nothing of a pull request merged into "main", and the user accepted it
    And pull request 7 is behind "release" and GitHub reports no conflict between them
    When Alondra looks at pull request 7 to merge it
    Then pull request 7 is merged into "release" at head "N"
    And no branch update is recorded for it
    And the node got no message and the user got no card

  Scenario Outline: The log says why a pull request was merged without being brought up to date
    Given the user accepted pull request 7 of "owner/repo" at head "N", and <case>
    When Alondra merges pull request 7 at "N"
    Then the daemon's log has one line that names pull request 7 of "owner/repo", the head "N" and says it was not brought up to date because <reason>

    Examples:
      | case                                                                                       | reason                                         |
      | it targets "release", not the default branch "main"                                        | it targets release, not the default branch main |
      | its project turns specs on without "engine"                                                | Probata does not read the specs of its project |
      | its project has no "alondra.toml"                                                          | Probata does not read the specs of its project |
      | it changes only "billing" and "main" gained only changes of "shipping"                     | nothing main gained clashes with it            |

  Scenario Outline: The log says what made a pull request be brought up to date
    Given the user accepted pull request 7 of "owner/repo" at head "N", and <case>
    When Alondra brings pull request 7 up to date
    Then the daemon's log has one line that names pull request 7 of "owner/repo", the head "N" and says it is brought up to date because <reason>

    Examples:
      | case                                                                | reason                                       |
      | it and "main" both changed files of "billing" and "shipping"        | it and main both change billing, shipping    |
      | "main" changed "specs/probata.toml"                                 | specs/probata.toml says how every check runs |
      | the specs at the head of "main" cannot be read                      | what main gained could not be read           |
      | merging it into "main" would leave "orders/checkout" to validate    | merging it into main would leave orders/checkout to validate |
      | what merging it into "main" would leave cannot be read              | what merging it into main would leave to validate could not be read |

  @id:released-worktree-is-made-again-for-a-conflict
  Scenario: An accepted pull request that conflicts only in derived files is merged although its worktree was released
    Given task "t1" delivered pull request 7 at head "N", and Alondra released the task's worktree while the task waited
    And GitHub reports that pull request 7 conflicts with "main", and only derived files conflict
    And every check holds a valid result, shared with "origin", on the updated branch
    When the user accepts pull request 7 and Alondra looks at it to merge it
    Then Alondra makes the worktree again on the branch it was on and brings pull request 7 up to date there
    And pull request 7 is merged at its new head
    And the node got no message and the user got no card

  @id:not-updatable-with-conflict-goes-back
  Scenario Outline: An accepted pull request that cannot be brought up to date and conflicts goes back to the node
    Given task "t1" delivered pull request 7 at head "N", which targets the branch "<base>", and the user accepted it
    And GitHub reports that pull request 7 conflicts with "<base>"
    And <obstacle>
    When Alondra looks at pull request 7 to merge it
    Then the node is told that pull request 7 conflicts with "<base>" and how to update the branch
    And pull request 7 stays open with its remote branch at head "N"
    And no update of its branch is left to finish

    Examples:
      | base    | obstacle                                                                                                |
      | main    | the task's worktree has uncommitted changes                                                             |
      | main    | the task's worktree is checked out at a commit the branch of "N" does not hold                          |
      | main    | the task has no worktree and Alondra did not release it                                                 |
      | main    | Alondra released the task's worktree while the task waited, and a file that is not derived conflicts too |
      | main    | only derived files conflict and "origin" refuses the push of the updated branch                         |
      | release | pull request 7 carries nothing of a pull request merged into "main"                                     |

  @id:merged-only-at-the-head-it-checked
  Scenario: GitHub is asked to merge only the head Alondra checked
    Given the user accepted pull request 7 and Alondra brought it up to date at head "H"
    And someone pushed another commit to the branch of pull request 7 after that
    When Alondra asks GitHub to merge pull request 7
    Then the merge request names head "H" as the only head it may merge
    And pull request 7 stays open

  @id:disjoint-merge-without-waiting
  Scenario: Pull requests that do not clash are merged without waiting for each other
    Given the user accepted pull request 7, which changes only "billing", and then pull request 8, which changes only "shipping"
    And a test of "billing" expired when pull request 7 was brought up to date and its run has not ended
    When Alondra looks at the accepted pull requests to merge them
    Then pull request 8 is merged at the head its node pushed while that test of pull request 7 still runs

  Scenario: Pull requests that do not clash do not wait for each other although their worktrees were released
    Given the user accepted pull request 7, which changes only "billing", and then pull request 8, which changes only "shipping"
    And Alondra released the worktrees of both tasks while they waited
    And a test of "billing" expired when pull request 7 was brought up to date and its run has not ended
    When Alondra looks at the accepted pull requests to merge them
    Then pull request 8 is merged at the head its node pushed while that test of pull request 7 still runs
    And the worktree of the task of pull request 8 stays released

  @id:same-component-in-acceptance-order
  Scenario: Pull requests that change the same component enter in the order the user accepted them
    Given the user accepted pull request 8 and then pull request 7, and both change files of "billing"
    When Alondra looks at the accepted pull requests to merge them
    Then pull request 8 is merged first
    And only after that pull request 7 is brought up to date with the "main" that holds pull request 8
    And pull request 7 is merged at a head where every check of "billing" holds a valid result

  @id:dependent-component-in-acceptance-order
  Scenario: A pull request that changes a component with a judgment on another's rules waits for it
    Given a rule of "invoices" is judged on files of "billing"
    And the user accepted pull request 7, which changes only "billing", and then pull request 8, which changes only "invoices"
    When Alondra looks at the accepted pull requests to merge them
    Then pull request 7 is merged first
    And only after that pull request 8 is brought up to date with the "main" that holds pull request 7

  @id:component-of-a-changed-file
  Scenario Outline: The component of a changed file comes from what the project says of it
    Given pull request 7 changes only <file>
    When Alondra reads what pull request 7 changes
    Then it changes <components>

    Examples:
      | file                                                                                | components                       |
      | "src/refund.rs", which carries "// implements: billing/refund-in-part"              | only "billing"                   |
      | "tests/label_test.rs", which carries "// spec: shipping/label-carries-address" | only "shipping"                |
      | "src/old.rs", which it deletes and which carried "// implements: billing"           | only "billing"                   |
      | "specs/invoices/totals.feature"                                                     | only "invoices"                  |
      | "fixtures/rates.json", without marks, which only the checks of "billing" read       | only "billing"                   |
      | "Cargo.lock", which "ignore" in "alondra.toml" names                                | no component                     |
      | "specs/probata.toml", which says how every check runs                               | what clashes with every change   |
      | "tools/report.py", which nothing names or reads                                     | no component                     |

  @id:order-survives-a-restart
  Scenario: The order of acceptance survives a restart of the daemon
    Given the user accepted pull request 8 and then pull request 7, both changing files of "billing"
    And the daemon stopped before either was merged
    When the daemon starts and looks at the accepted pull requests
    Then pull request 8 is merged before pull request 7

  @id:other-engine-merges-as-before
  Scenario: A project Alondra's own engine reads is merged as before the queue
    Given a project whose "alondra.toml" turns specs on without "engine"
    And the user accepted pull request 7, which is only behind "main" and conflicts with nothing
    When Alondra looks at pull request 7 to merge it
    Then pull request 7 is merged at the head the node pushed
    And no branch update is recorded for it and Alondra ran no suite

  Scenario: A pull request delivered again with nothing left to validate is merged although its worktree was released
    Given Alondra brought pull request 7 up to date at head "H", it went back to the node, and every check is valid at "H" and shared with "origin"
    And "H" still holds the head of "main"
    And Alondra released the task's worktree while the task waited
    And the repository's main checkout is at a commit other than "H"
    When the node delivers pull request 7 again at "H" and Alondra looks at it to merge it
    Then pull request 7 is merged at "H" with the acceptance the user gave before
    And the task's worktree stays released
    And the node got no message about the merge

  Scenario: A worktree released before the updated head was read is made again to read it
    Given Alondra brought the accepted pull request 7 up to date at head "H" and released the task's worktree before it read what "H" lacks
    And the repository's main checkout is at a commit other than "H"
    And every check holds a valid result, shared with "origin", at "H"
    When Alondra looks at pull request 7 to merge it
    Then the task's worktree exists again at the same path before anything of "H" is read
    And pull request 7 is merged at "H" and the node got no message about the merge

  Scenario: An updated head with no worktree to read it in goes back to the node saying so
    Given Alondra brought the accepted pull request 7 up to date at head "H" and released the task's worktree before it read what "H" lacks
    And that worktree cannot be made again
    When Alondra looks at pull request 7 to merge it
    Then pull request 7 is not merged
    And the node is told that Alondra could not read what is left to validate at "H" because the task has no worktree
