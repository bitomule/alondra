@spec:phone-push.live-activity-counts @bazel
Feature: The iPhone's Live Activity counts the cards the user sees
  The Live Activity, the app's icon and the Waiting for You tab show one number for what waits: the
  cards listed in Waiting for You, the ones that are only read included. Tasks that wait are not
  counted apart, since a card may belong to no task and a task may have several cards.

  Scenario: The Mac counts every card of Waiting for You
    Given a Waiting for You with a question of a task, a question of no task and a card that is only read
    When the Mac tells the phone its counts
    Then the Live Activity gets an Inbox of 3
    And the number for the app's icon is 3

  Scenario: The open app counts the same cards as the Mac
    Given an open app whose Mac lists 2 cards that ask for something and 1 that is only read
    When the app writes its counts to the Live Activity
    Then it writes an Inbox of 3
    And its icon and its Waiting for You tab show 3

  Scenario: The Live Activity shows the Inbox and what is working
    Given a Live Activity with an Inbox of 2 and 5 tasks working
    When iOS draws it on the Lock Screen, in the Dynamic Island, in CarPlay or on the Apple Watch
    Then the only counts it shows are the Inbox and Working

  Scenario: A new card reaches the Live Activity with its notification
    Given a phone that was told an Inbox of 0
    When a card arrives in Waiting for You
    Then the Mac sends an Inbox of 1 to the relay 1 second later, marked as urgent

  Scenario: Cards that arrive together go as one report
    Given a phone that was told an Inbox of 0
    When a card arrives in Waiting for You and 2 more arrive within the next second
    Then the Mac sends one report, with an Inbox of 3

  Scenario: A change that adds no card waits 5 seconds
    Given a phone that was told an Inbox of 2 and 3 tasks working
    When a fourth task starts working
    Then the Mac sends its counts 5 seconds after that change

  Scenario: An app from before this change still reads the reports
    Given an iPhone app that needs the field "waiting" in each report of a Mac
    When the Mac seals its counts for that phone
    Then the report still carries "inbox", "waiting" and "working" as numbers
