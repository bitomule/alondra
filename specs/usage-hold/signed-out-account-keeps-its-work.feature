@spec:usage-hold.signed-out-account-keeps-its-work
@decision:account-usage/a-signed-out-account-keeps-its-work
Feature: Work that falls on a signed-out account waits for its sign-in instead of moving to another account
  Signing in again is a quick fix only the user makes, and an account whose sign-in expired keeps
  the prompt cache of its conversations. So a signed-out account keeps its work: nothing that
  would run on it starts on another account by itself while it is signed out. A task whose
  conversation runs on it, a new start (a new task, a reopened task, a change of role) and the
  orchestrator all wait for its sign-in, and the status header tells the user to sign in. The user's distribution between
  accounts still decides where new work goes: it counts the signed-out account by its last usage
  reading, and only the work it gives to that account waits; the work it gives to another account
  with room starts there. A signed-out account Alondra never measured on this Mac, or whose last
  reading shows its session or week used up, holds no work: the distribution chooses among the
  others. The wait ends on an event, never on a clock of its own: the account check or an answer
  of Claude sees the account signed in again, and the waiting work starts on it.
  In every scenario the Mac has the Claude accounts "Personal" and "Work", both on and paid by
  subscription, and the distribution between accounts gives new work to the account with the most
  room left, unless the scenario says otherwise.

  @id:new-work-waits-for-the-signed-out-account @unit
  Scenario: New work the distribution gives to the signed-out account waits for its sign-in
    Given a usage reading of "Personal" shows 46 % left and one of "Work" shows 28 % left
    And the sign-in of "Personal" expired
    When a new task asks for an account to start on
    Then no account is chosen for it and the start is refused with "account_signed_out", naming "Personal"
    And no host starts for the task on "Work"
    And when "Personal" is signed in again the task's start chooses "Personal"

  @id:new-work-goes-where-the-distribution-sends-it @unit
  Scenario: New work the distribution gives to another account starts there
    Given a usage reading of "Personal" shows 20 % left and one of "Work" shows 70 % left
    And the sign-in of "Personal" expired
    When a new task asks for an account to start on
    Then the task's start chooses "Work"

  @id:task-with-a-conversation-waits @unit
  Scenario: A task whose conversation runs on the signed-out account waits for it
    Given a task whose native conversation runs on "Personal"
    And a usage reading of "Personal" shows 20 % left and one of "Work" shows 70 % left
    And the sign-in of "Personal" expired
    When the task's next execution asks for an account
    Then the start is refused with "account_signed_out", naming "Personal"
    And no host starts for the task on "Work"

  @id:orchestrator-waits-for-its-account @unit
  Scenario: The orchestrator waits for the sign-in of the account its conversation runs on
    Given the orchestrator's conversation runs on "Personal"
    And a usage reading of "Personal" shows 20 % left and one of "Work" shows 70 % left
    And the sign-in of "Personal" expired
    When the orchestrator has messages to read
    Then its account selection is refused with "account_signed_out", naming "Personal"
    And no batch of the orchestrator runs on "Work"
    And when "Personal" is signed in again its next batch runs on "Personal"

  @id:never-measured-account-holds-no-work @unit
  Scenario: A signed-out account never measured on this Mac holds no work
    Given "Personal" has no usage reading on this Mac and is signed out
    And a usage reading of "Work" shows 28 % left
    When a new task asks for an account to start on
    Then the task's start chooses "Work"

  @id:used-up-account-holds-no-work @unit
  Scenario: A signed-out account whose last reading shows its week used up holds no work
    Given a usage reading of "Personal" shows its weekly limit 100 % used, resetting in 3 days
    And a usage reading of "Work" shows 28 % left
    And the sign-in of "Personal" expired
    When a new task asks for an account to start on
    Then the task's start chooses "Work"
