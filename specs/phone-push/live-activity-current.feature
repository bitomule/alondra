@spec:phone-push.live-activity-current @bazel
Feature: The iPhone's Live Activity shows the latest counts it was sent
  With the app closed or in the background only a push updates the Live Activity. A push can wake
  the app for a few seconds, and what the app remembers from the last time it was open is older
  than what the push brought.

  Scenario: An app woken in the background leaves the counts of the push
    Given a Live Activity where the app wrote an Inbox of 1 before it went to the background
    And a later push that brought an Inbox of 4
    When the app wakes in the background and its Mac answers a request
    Then the Live Activity still shows an Inbox of 4
    And the app writes nothing to it

  Scenario: The app's counts are current only once the Mac confirms them
    Given a phone that lost its connection while it showed an Inbox of 1
    When its Mac answers again
    Then the counts of the app stay marked as not current
    And they are current once the Mac confirms the queue on screen

  Scenario: An app back in the foreground writes the counts the Mac confirms
    Given a Live Activity where a push brought an Inbox of 4
    When the app comes to the foreground and its Mac confirms an Inbox of 2
    Then the Live Activity shows an Inbox of 2

  Scenario: An app started in the background registers the token of a new Live Activity
    Given an app that iOS started in the background, with no window and its pairings not read yet
    When iOS hands it the update token of a Live Activity that a push started
    Then the app reads its saved pairings once
    And it registers that token at the relay

  Scenario: What changed before the token arrived goes out when it arrives
    Given a Live Activity that a push started and whose update token the phone has not registered
    And a report its Mac sent 3 minutes after that start
    When the phone registers the update token
    Then the relay sends that report to Apple with no other report

  Scenario: A change that waits goes out with no other report
    Given a Live Activity updated 30 seconds ago
    When its Mac reports once and nothing more
    Then the relay sends that report to Apple 60 seconds after the last update

  Scenario: An update Apple fails to take is sent again
    Given a Live Activity whose last update Apple refused with a server error
    When no other report arrives
    Then the relay sends the latest report again within 2 minutes

  Scenario: An Inbox that grows soon after another still gets its high priority push
    Given an active Live Activity outside quiet hours whose last priority 10 update left 3 minutes ago
    When its Mac reports that the Inbox grew
    Then the relay sends the report with priority 5 within 60 seconds
    And it sends the latest report with priority 10 between 5 and 6 minutes after the last priority 10 update
