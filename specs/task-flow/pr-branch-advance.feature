@spec:pr-records.pr-branch-advance @bazel
Feature: A pull request whose branch moved is still the same pull request
  A task's record of a pull request keeps the branch the pull request comes from. Alondra learns
  it from the first good read of the pull request on GitHub and keeps it; a branch the node
  gives when it registers the pull request is only a hint until a read says otherwise. When a
  later read finds the pull request of that number at the same address on that branch, it is the
  record's pull request even though its head moved since the record was made. Only another branch
  at the address means the name was reused.

  @id:read-fills-the-missing-branch
  Scenario: A record registered without a branch gets it from the first good read
    Given task "t" registers pull request 42 of "ana/lumo" at head "h1" without a branch
    When a read at that address finds pull request 42 on branch "csv-export"
    Then the record of pull request 42 names branch "csv-export"
    And a later read that finds branch "other" does not change it

  @id:registered-branch-is-a-hint
  Scenario: A branch the node registers is kept until a read replaces the hint
    When task "t" registers pull request 42 of "ana/lumo" at head "h1" from branch "csv-export"
    Then the record of pull request 42 names branch "csv-export"
    And registering it again at head "h2" without a branch keeps branch "csv-export"

  Scenario: The first good read replaces the branch the node registered
    Given task "t" registered pull request 42 of "ana/lumo" at head "h1" from branch "csv-export"
    When a read at that address finds pull request 42 at that same head "h1" on branch "renamed"
    Then the record is confirmed as that pull request and names branch "renamed"

  @id:advanced-branch-is-the-same-pull-request
  Scenario: A new head on the recorded branch is the same pull request
    Given a record of pull request 42 of "ana/lumo" at head "h1" on branch "csv-export", not yet verified
    And the branch is not among the branches of task "t"'s worktrees
    When a read at that address finds pull request 42 on branch "csv-export" at head "h2"
    Then the record is confirmed as that pull request
    And the record stays one of the task's pull requests

  @id:another-branch-is-a-reused-address
  Scenario: Another branch at the address still means a reused name
    Given a record of pull request 42 of "ana/lumo" at head "h1" on branch "csv-export", not yet verified
    When a read at that address finds pull request 42 on branch "unrelated" at head "h2"
    Then the record cannot be checked because the address names another pull request
