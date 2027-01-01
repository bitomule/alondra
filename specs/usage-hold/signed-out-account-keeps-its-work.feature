@spec:usage-hold.signed-out-account-keeps-its-work
@decision:account-usage/a-signed-out-account-keeps-its-work @bazel
Feature: Work that falls on a signed-out account waits for its sign-in instead of moving to another account
  Signing in again is a quick fix only the user makes, and an account whose sign-in expired keeps
  the prompt cache of its conversations. So a signed-out account keeps its work: nothing that
  would run on it starts on another account by itself while it is signed out. A task whose
  conversation runs on it, a new start (a new task, a reopened task, a change of role) and the
  orchestrator all wait for its sign-in. The user's distribution between accounts still decides
  where new work goes: it counts the signed-out account by its last usage reading, and only the
  work it gives to that account waits; the work it gives to another account with room starts
  there. A signed-out account Alondra never measured on this Mac, or whose last reading shows its
  session or week used up, holds no work: the distribution chooses among the others. The wait ends
  on an event, never on a clock of its own: once the account is signed in again, the waiting work
  starts on it.
  In every scenario the Mac has the Claude accounts "Personal" and "Work", both on and paid by
  subscription, and the distribution between accounts gives new work to the account with the most
  room left, unless the scenario says otherwise.

  @id:new-work-waits-for-the-signed-out-account
  Scenario: New work the distribution gives to the signed-out account waits for its sign-in
    Given a usage reading of "Personal" shows 46 % left and one of "Work" shows 28 % left
    And the sign-in of "Personal" expired
    When a new task asks for an account to start on
    Then no account is chosen for it and the start is refused with "account_signed_out", naming "Personal"
    And no host starts for the task on "Work"
    And when "Personal" is signed in again the task's start chooses "Personal"

  @id:new-work-goes-where-the-distribution-sends-it
  Scenario: New work the distribution gives to another account starts there
    Given a usage reading of "Personal" shows 20 % left and one of "Work" shows 70 % left
    And the sign-in of "Personal" expired
    When a new task asks for an account to start on
    Then the task's start chooses "Work"

  @id:task-with-a-conversation-waits
  Scenario: A task whose conversation runs on the signed-out account waits for it
    Given a task whose native conversation runs on "Personal"
    And a usage reading of "Personal" shows 20 % left and one of "Work" shows 70 % left
    And the sign-in of "Personal" expired
    When the task's next execution asks for an account
    Then the start is refused with "account_signed_out", naming "Personal"
    And no host starts for the task on "Work"

  @id:orchestrator-waits-for-its-account
  Scenario: The orchestrator waits for the sign-in of the account its conversation runs on
    Given the orchestrator's conversation runs on "Personal"
    And a usage reading of "Personal" shows 20 % left and one of "Work" shows 70 % left
    And the sign-in of "Personal" expired
    When the orchestrator has messages to read
    Then its account selection is refused with "account_signed_out", naming "Personal"
    And no batch of the orchestrator runs on "Work"
    And when "Personal" is signed in again its next batch runs on "Personal"

  @id:never-measured-account-holds-no-work
  Scenario: A signed-out account never measured on this Mac holds no work
    Given "Personal" has no usage reading on this Mac and is signed out
    And a usage reading of "Work" shows 28 % left
    When a new task asks for an account to start on
    Then the task's start chooses "Work"

  @id:used-up-account-holds-no-work
  Scenario: A signed-out account whose last reading shows its week used up holds no work
    Given a usage reading of "Personal" shows its weekly limit 100 % used, resetting in 3 days
    And a usage reading of "Work" shows 28 % left
    And the sign-in of "Personal" expired
    When a new task asks for an account to start on
    Then the task's start chooses "Work"

  Scenario: A signed-out account whose last reading shows its session used up holds no work
    Given the distribution between accounts follows the user's order, with "Personal" first
    And a usage reading of "Personal" shows its 5-hour session 100 % used and not reset yet
    And a usage reading of "Work" shows 28 % left
    And the sign-in of "Personal" expired
    When a new task asks for an account to start on
    Then the task's start chooses "Work"

  @id:role-change-waits-for-the-sign-in
  Scenario: A change of role waits for the sign-in of its account
    Given a task in stages whose plan the user approved and whose implementer is to start on "Personal"
    And the sign-in of "Personal" expired
    When Alondra tries to start the implementer
    Then no host starts for it and no card asks the user
    And once "Personal" is signed in again and its models are read, the implementer starts

  @id:reopened-task-waits-for-the-sign-in
  Scenario: A reopened task the distribution gives to the signed-out account waits for its sign-in
    Given a usage reading of "Personal" shows 46 % left and one of "Work" shows 28 % left
    And the sign-in of "Personal" expired
    When a task that ended is reopened
    Then no host starts for it and no card asks the user
    And when "Personal" is signed in again exactly one host starts for it, on "Personal"

  # A sign-in card names the credential the account had when the task stopped. Once the account
  # has another, nothing that happens to the new credential can end that card, so the account
  # being signed in, the user's answer and a move each end it: no task waits on a card that
  # nothing may close.
  @id:later-sign-in-ends-earlier-holds
  Scenario: Signing in again with a later credential lets the waiting tasks go on
    Given a task waits because the sign-in of "Personal" expired
    And the user signed in to "Personal" with another email, then again with its own
    When Alondra sees "Personal" signed in
    Then the task's sign-in card is withdrawn and the task goes on

  @id:i-signed-in-ends-an-earlier-hold
  Scenario: "I signed in" on the card of an earlier sign-in lets its task go on
    Given a task waits on a sign-in card of "Personal" that names an earlier credential than the account has
    When the user answers "I signed in"
    Then the answer is accepted and the task goes on

  @id:move-ends-an-earlier-hold
  Scenario: Moving a task off the card of an earlier sign-in lets it go on
    Given a task waits on a sign-in card that names an earlier credential than its account has
    When the user moves the task to "Work"
    Then the card is withdrawn and the task starts on "Work"

  Scenario: Every task of a signed-out account waits behind one card, whichever sign-in each card names
    Three tasks can stop on different sign-ins of one account. The user has one thing to do, so
    Waiting for You asks once, in the user's language, and one push announces it.
    Given 3 tasks wait because the sign-in of "Personal" expired, and one of them stopped on an earlier sign-in than the other two
    When Waiting for You is read in Spanish
    Then it lists 1 sign-in card, whose need is "Inicia sesión en la cuenta de Claude Personal en el Mac"
    And its reason starts with "La sesión de Personal caducó y esperan 3 tareas."
    And the 3 stops sent 1 push

  Scenario Outline: The sign-in the provider's program records ends only the waits that began before it
    Claude Code and Codex write in the account's folder when its session last worked. Alondra
    follows that file while a task waits for the account, so the user presses nothing.
    Given 3 tasks wait since 15:03 because the sign-in of the <provider> account "Personal" expired
    When <provider> records in the folder of "Personal" that its session worked at <time>
    Then <cards> sign-in cards are open and <going> tasks go on

    Examples:
      | provider | time  | cards | going |
      | Claude   | 15:08 | 0     | 3     |
      | Claude   | 15:00 | 3     | 0     |
      | Codex    | 15:08 | 0     | 3     |
      | Codex    | 15:00 | 3     | 0     |

  Scenario Outline: Pressing "I signed in" on a card that already ended is a success
    Given a sign-in card that ended because <ended>
    When the user presses "I signed in" on a screen that still shows it
    Then the answer is "applied" with the stamp "Ya estaba hecho" in Spanish and "Already done" in English
    And no task changes

    Examples:
      | ended                             |
      | Alondra saw the account signed in |
      | the user had already pressed it   |

  Scenario Outline: A task that waits on a sign-in card nobody can answer goes on
    An older version could leave a task waiting on such a card. Alondra ends the wait when it
    next checks the accounts, which it does as it starts.
    Given a task waits on a sign-in card of "Personal" that <state>
    When Alondra checks its accounts and "Personal" is signed in
    Then the task goes on and no longer waits on that card

    Examples:
      | state                |
      | was withdrawn        |
      | was already answered |

  Scenario: Waiting for You lists a question only while its answer would be accepted
    Given an open question, a withdrawn one, an answered one and one of a task that ended
    When Waiting for You is read
    Then it lists only the open question
    And answering each of the other three is refused
