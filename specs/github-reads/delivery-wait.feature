@spec:github-reads.delivery-wait
@decision:a-github-limit-holds-its-own-budget
Feature: A delivery GitHub's limit holds back waits for GitHub, and Alondra wakes its node
  A final result refused because GitHub's rate limit holds the read of its pull requests leaves its
  task waiting for GitHub. Alondra keeps that wait with the task, so a restart does not lose it. The
  node ends its turn and spends nothing: the wait explains the end of the turn, so it is no empty
  turn, and the user has nothing to do. On the first read of a pull request GitHub answers after
  that, Alondra tells the node once to present its result again, and the new presentation reads
  GitHub anew. A delivery that goes through, or a task that ends, takes the wait with it.

  @id:held-delivery-waits @unit
  Scenario: A node that ends its turn after GitHub's limit held its delivery waits for GitHub
    Given the final result "d1" of task "t-1" was refused with code "github_unreachable" because GitHub's rate limit holds the reads of pull requests
    And the refusal told the node to end its turn, for Alondra tells it when GitHub answers
    When the node ends its turn while the limit lasts
    Then the task reads "Queued · waits for GitHub · resumes by itself"
    And the task holds no working slot
    And Alondra sends the node no empty-turn wake and opens no stall case
    And the user gets no card

  @id:woken-once-on-the-first-good-read @unit
  Scenario: The first good read of GitHub tells the node once to present again
    Given task "t-1" waits for GitHub with its final result "d1" held back
    When GitHub answers the read of a pull request, and then answers 3 more rounds of the PR watcher
    Then the node of "t-1" is told exactly once that GitHub answers again and to present its result again with present_result
    And the task no longer waits for GitHub
    And presenting "d1" again reads its pull request from GitHub anew

  @id:refused-read-keeps-the-wait @unit
  Scenario: A read GitHub refuses again keeps the wait
    Given task "t-1" waits for GitHub with its final result "d1" held back
    When the time GitHub gave comes and GitHub refuses the next read for its rate limit again
    Then task "t-1" still waits for GitHub
    And its node is told nothing

  @id:survives-a-restart @unit
  Scenario: The wait survives a restart of Alondra
    Given task "t-1" waits for GitHub with its final result "d1" held back and its node ended its turn
    When Alondra restarts and GitHub answers its first read of a pull request
    Then the node of "t-1" is told exactly once to present its result again

  @id:held-again-is-told-again @unit
  Scenario: A delivery held back a second time waits again and is told again
    Given the node of "t-1" was told that GitHub answers again after "d1" was held back
    When it presents "d1" again, GitHub's rate limit holds it back once more and GitHub answers later
    Then the task waited for GitHub a second time
    And the node was told twice in all, once for each time "d1" was held back

  @id:delivery-ends-the-wait @unit
  Scenario: A delivery that goes through ends the wait
    Given the final result "d1" of task "t-1" was held back by GitHub's rate limit
    When the node presents its result again and it is accepted before the PR watcher reads GitHub
    Then the task no longer waits for GitHub
    And the node is not told to present again when GitHub answers the PR watcher

  @id:end-of-task-ends-the-wait @unit
  Scenario: A task that ends takes its wait with it
    Given task "t-1" waits for GitHub with its final result "d1" held back
    When the user cancels "t-1"
    Then the task no longer waits for GitHub
    And its node is not told to present again when GitHub answers

  @id:closed-pull-request-is-still-read @unit
  Scenario: A held delivery whose pull request reads as closed is woken too
    Given task "t-1" waits for GitHub and the only pull request Alondra knows of any task is its own, recorded as closed
    When the time GitHub gave comes and GitHub answers
    Then the PR watcher reads that pull request
    And the node of "t-1" is told exactly once to present its result again

  @id:other-failures-do-not-wait @unit
  Scenario: A delivery refused for another failure of GitHub does not wait for it
    Given GitHub answers the read of owner/site#7 with "HTTP 502" and no rate limit
    When a node presents its final result with owner/site#7
    Then the result is refused with code "github_unreachable"
    And the task does not wait for GitHub
