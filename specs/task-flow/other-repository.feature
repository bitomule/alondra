@spec:task-flow.other-repository
Feature: A task with pull requests in another repository
  A task may hold pull requests of its own repository, the one its worktree belongs to, and of
  other repositories. Alondra compares the task's work only with the base of its own
  repository: a commit of another one does not exist in the worktree. A pull request of another
  repository is delivered without being read with this repository's specs, with its own card
  and its own merge. A pull request is of another repository when it lives at an address other
  than the worktree's GitHub origin; when the worktree has no GitHub origin, every pull request
  counts as its own.

  @id:validation-ignores-another-repository
  Scenario: Asking for validation with only a pull request of another repository
    Given a task in "owner/app" whose only open pull request is in "owner/tool", where GitHub reports a tip of "main" that the worktree does not hold
    When the agent calls "ready_for_validation"
    Then a round opens with exactly the items it would list if the task had no pull request

  @id:own-pull-request-gives-the-base
  Scenario: The base comes from the pull request of the task's own repository
    Given a task in "owner/app" with an open pull request in "owner/tool" and then one in "owner/app"
    When the agent calls "ready_for_validation"
    Then the branch's ledger is compared with the base of the pull request in "owner/app"

  @id:delivers-both
  Scenario: Pull requests of both repositories are delivered together
    Given a task in stages in "owner/app" with everything validated on its pull request, and an open pull request in "owner/tool" whose base is "next"
    When the validator presents both as its final result
    Then the delivery is accepted with both pull requests

  @id:own-work-still-checked
  Scenario: Delivering only another repository still checks the task's own commit
    Given a task in stages in "owner/app" whose worktree commit lists "billing/unit" (suite) as not validated
    When its final result carries only a pull request in "owner/tool"
    Then it is refused with "validation_required" naming "billing/unit (suite)"

  @id:registers-its-own-base
  Scenario: A pull request of another repository keeps its own base branch
    Given a task in stages in "owner/app" whose pull requests Alondra has read against "main"
    When the agent registers a pull request of "owner/tool" whose base is "next"
    Then it is registered
    And a pull request of "owner/app" whose base is "next" is refused with "pr_base_unexpected"
