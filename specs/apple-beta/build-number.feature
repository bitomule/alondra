@spec:apple-beta.build-number
Feature: The version and build number of the Apple apps only go up
  The iPhone and Mac apps share one App Store Connect record and one file, "tools/shared.bzl", which
  holds their marketing version and their build number. TestFlight never offers a build lower than the
  one a tester has, so a number that is not above every build App Store Connect holds is refused before
  anything is built. Raising the number changes that file alone, and reopens no validation.

  @id:lower-version-refused @unit
  Scenario: A version lower than one already uploaded is refused
    Given App Store Connect holds the builds 36 of "0.2.49", 37 of "0.1.1" and 38 of "0.1.2"
    When the version guard checks the version "0.1.2" with the build 39
    Then it refuses it with "version 0.1.2 is lower than 0.2.49 already in App Store Connect"
    And it accepts "0.3.0" with the build 39

  @id:same-version-needs-a-higher-build @unit
  Scenario: The same version needs a build number above the last one uploaded
    Given App Store Connect holds the build 36 of "0.2.49"
    When the version guard checks the version "0.2.49"
    Then it refuses the build 36 with "build 36 of 0.2.49 is not above build 36 already in App Store Connect"
    And it accepts the build 37

  @id:unreadable-answer-refused @unit
  Scenario: Without an answer from App Store Connect the version guard refuses
    Given "asc builds list" ends with exit 1, or answers with something that is not JSON
    When the version guard reads the uploaded builds
    Then it ends with an error instead of taking the list as empty

  @id:raised-with-its-tag @unit
  Scenario: Raising the build number leaves a release commit and its tag, or nothing
    Given a checkout whose "tools/shared.bzl" holds the version "0.3.0" and the build 71
    When "make increment-version" runs
    Then the last commit is "🔖 Release 0.3.0 (72)" and the tag "v0.3.0-72" names it
    And when git refuses that commit, neither the commit nor the tag exists
