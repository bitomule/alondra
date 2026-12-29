@spec:delivered-prs.other-repository
Feature: Validating a task with pull requests in another repository
  The ledger of a task's branch is compared with a base of the task's own repository, the one its
  worktree belongs to: a commit of another repository does not exist there. A pull request is of
  another repository when it lives at an address other than the worktree's GitHub origin; when the
  worktree has no GitHub origin, every pull request counts as its own. How such a pull request is
  delivered is said by task-flow.other-repository-prs.

  @id:validation-ignores-another-repository @unit
  Scenario: Asking for validation with only a pull request of another repository
    Given a task in "owner/app" whose only open pull request is in "owner/tool", where GitHub reports a tip of "main" that the worktree does not hold
    When the agent calls "ready_for_validation"
    Then a round opens with exactly the items it would list if the task had no pull request

  @id:own-pull-request-gives-the-base @unit
  Scenario: The base comes from the pull request of the task's own repository
    Given a task in "owner/app" with an open pull request in "owner/tool" and then one in "owner/app"
    When the agent calls "ready_for_validation"
    Then the branch's ledger is compared with the base of the pull request in "owner/app"
