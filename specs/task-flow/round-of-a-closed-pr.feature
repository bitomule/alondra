@spec:pr-records.round-of-a-closed-pr
@decision:validation-rounds/a-validator-judges-only-the-code-against-its-specs @bazel
Feature: A round of validation ends with the pull request it validates
  A round validates one commit. When the pull request at that commit is closed without merging,
  nobody will deliver that commit, so the round has nothing left to validate: it ends as blocked,
  saying which pull request was closed, and holds no later delivery. The same happens when the
  task's last open pull request of its own repository closes without merging, even if the round
  received an earlier commit of it. A round on the commit of another open pull request goes on.

  @id:round-ends
  Scenario: The round of a pull request closed without merging ends
    Given a task without stages whose pull request "owner/app#4" merged
    And its round 1 validates the commit of its open pull request "owner/app#8" and still lists the suite "legacy/all-tests"
    When "owner/app#8" is closed without merging
    Then round 1 ends with state "blocked" and findings that name "owner/app#8"
    And a final result without a pull request is not refused with "validation_pending"

  @id:validator-hands-back
  Scenario: A validator working on that round hands over to an implementer
    Given a task in stages whose pull request "owner/app#4" merged
    And a validator works on its round 1, on the commit of its open pull request "owner/app#8"
    When "owner/app#8" is closed without merging
    Then round 1 ends with state "blocked"
    And the task hands over to a new implementer

  Scenario: The round on an earlier commit of the last open pull request ends too
    Given a task whose round 1 validates commit "c1" of "owner/app#8", its only open pull request of that repository
    And "owner/app#8" is now at commit "c2"
    When "owner/app#8" is closed without merging
    Then round 1 ends with state "blocked" and findings that name "owner/app#8"

  @id:another-round-goes-on
  Scenario: Closing another pull request leaves the round open
    Given a task whose round 1 validates the commit of its open pull request "owner/app#8"
    And its other open pull request "owner/app#9" is at another commit
    When "owner/app#9" is closed without merging
    Then round 1 is still open on the same commit
