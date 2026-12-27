@spec:ci.apps-build
Feature: The Apple apps compile before a change is delivered
  Neither the tests of the Apple modules nor the check of a pull request compiles the iPhone app's
  own sources, so an app that no longer compiles could be delivered and merged. One suite builds the
  iPhone app and the Mac app, and it is pending again whenever a file under "apple/" or
  "fixtures/views/" changes. A delivery needs it passed, and Bazel reuses what did not change.

  @apps
  Scenario: A change that leaves an app without compiling does not pass
    Given a change to the sources the iPhone app or the Mac app is built from
    When "bazelisk test //apple:ios_app_build_test //apple:mac_app_build_test" runs
    Then it passes only when "//apple:AlondraiOS" and "//apple:AlondraMac" both compile
