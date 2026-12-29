@spec:view-protocol.view-budget
Feature: What a screen may cost is checked before a change merges
  Preparing any view of a real-size domain, and applying any action of the user to one, has a budget
  in CPU instructions, which do not depend on how loaded the machine is. Only a real Mac counts
  them, so the check runs on one with the rest of a change's validation, its result goes to the
  ledger, and a release asks for that result instead of measuring again.

  @id:every-view-fits @speed
  Scenario: Every view and every action fits its budget
    Given a domain of 294 tasks, 295 nodes and 1866 cards for the views, and one five times larger for the actions
    When each family of views is rendered cold five times, and each action of the user is applied five times
    Then the median of each view is at most 750 million instructions and that of each action at most 1000 million
    And a family of views with no measured key fails the check

  @id:reopened-by-what-it-measures @bazel
  Scenario: A change to the code the budget measures asks for the budget again
    Given the crates of this repository that "//crates/views:views_budget_test" builds on
    When they are compared with the inputs the method "speed" declares in "specs/probata.toml"
    Then every one of them is an input, so a change to any of their files leaves the check without a valid result
