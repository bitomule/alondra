@spec:apple-beta.signed-build
Feature: What goes to TestFlight is the build that was checked
  "make build-release" builds the iPhone and Mac apps for TestFlight from a committed checkout, signs
  them with the App Store profiles and checks the result. What it leaves to upload is the copy it
  checked. It uploads nothing.

  @id:committed-checkout @unit
  Scenario: Only the beta notes may be outside the commit
    Given a checkout whose only change is the untracked file ".beta_notes" at its root
    When the release build checks that the checkout is committed
    Then it goes on
    And with any other changed or untracked file it stops and names that file

  @id:store-profile-per-bundle @unit
  Scenario: The iPhone app and each of its extensions have an App Store profile
    When the profiles of the iPhone release build are listed
    Then they are one for the app, one for its notification service and one for its Live Activity

  @id:checked-copy-ships @unit
  Scenario: Another build that replaces the output does not change what ships
    Given an app archive copied and checked by the release build
    When another build replaces the archive at the original path
    Then the archive left to upload has the bytes that were checked
