@spec:antigravity-keys.signed-out
@decision:antigravity-accounts/antigravity-refused-key-signs-the-account-out @bazel
Feature: A signed-out Antigravity account holds its task until the user signs in
  If agy refuses a node's account before it takes the node's input,
  because the account is not signed in or has no usable key, the host
  reports it and Alondra marks the account signed out, so no other work
  starts on it. The task waits on a card that says how to sign in and lets
  the user try again once they have. Alondra never signs in for the user and
  never starts another host for the task while it waits.
  A key Google refuses during a turn is treated the same way. agy accepts any
  key when it authenticates and reports the refusal as the text of a turn that
  ends "end_turn" with no usage of the model, so the host reads Google's typed
  error from the steps that turn added to the session's log, as it does for a
  used-up quota (antigravity.quota), and never the text of the turn. Only an
  account that reaches Google with a key of its own is signed out this way.

  @id:refusal-signs-the-account-out
  Scenario: A host refused for its sign-in signs its account out and asks to sign in
    Given a signed-in default Antigravity account running a task's turn
    When the task's host is lost because its account was refused for its sign-in
    Then the account is "SignedOut"
    And the task needs the user, on a card titled "Sign in to Antigravity outside Alondra"
    And the card offers to try the task again once the user has signed in

  @id:no-other-host-while-signed-out
  Scenario: A task whose account is not signed in waits on the card and starts no other host
    Given a task on an Antigravity account whose host refuses its first input with "authentication_required" before agy takes it
    When the daemon rests for ten minutes
    Then the home screen shows "Sign in to Antigravity outside Alondra"
    And exactly one host started, and it played its transcript to the end

  Scenario Outline: The card says how to sign in
    Given a task that waits on the card "Sign in to Antigravity outside Alondra" because <cause>
    When the user reads the card in English
    Then it says "<how>"

    Examples:
      | cause                                                  | how                                                                                                                                  |
      | agy refused its account before taking its input        | Sign in with the command Accounts shows for it, or set its key, then press Try again.                                                 |
      | Google refused the key of "Studio" during a turn       | Set its key in the account's settings, or run alondra accounts set-key antigravity/studio on the Mac, then press I signed in.          |

  @id:a-key-refused-during-a-turn-holds-the-task
  Scenario: A key Google refuses during a turn holds the task
    Given a task whose node runs on the named "api_key" account "studio"
    When Google refuses the account's key during the node's turn
    Then the turn does not end completed and its input is not consumed
    And the account is "SignedOut" and takes no more nodes
    And Accounts says "Google refused this account's key: save another one", and "Google rechazó la clave de esta cuenta: guarda otra" in Spanish
    And the task waits on the card "Sign in to Antigravity outside Alondra"

  @id:errors-that-refuse-a-key
  Scenario Outline: Which of Google's errors refuse a key
    Given a node on an "api_key" account whose turn ended "end_turn" with no usage
    And the turn's error step in the session's log holds the HTTP code <code>, the status "<status>" and the ErrorInfo reason "<reason>"
    When the turn ends
    Then the turn ends as <outcome>

    Examples:
      | code | status             | reason                  | outcome                    |
      | 400  | INVALID_ARGUMENT   | API_KEY_INVALID         | a refused key              |
      | 401  | UNAUTHENTICATED    | none                    | a refused key              |
      | 403  | PERMISSION_DENIED  | none                    | a refused key              |
      | 403  | PERMISSION_DENIED  | API_KEY_SERVICE_BLOCKED | a refused key              |
      | 400  | INVALID_ARGUMENT   | none                    | a rate limit with no reset |
      | 429  | RESOURCE_EXHAUSTED | none                    | a rate limit with no reset |
      | 503  | UNAVAILABLE        | none                    | a rate limit with no reset |

  @id:only-a-key-account-is-refused-by-its-key
  Scenario: The same error on an account without a key does not sign it out
    Given a node on a Google-signed-in Antigravity account whose turn ended "end_turn" with no usage
    And the turn's error step in the session's log holds the HTTP code 403 and the status "PERMISSION_DENIED"
    When the turn ends
    Then the turn ends "ApiFailed(rate_limit, status=429, resets=none)"
    And the account is still "SignedIn"

  @id:new-key-lets-the-task-go-on
  Scenario: The held task goes on once another key is saved
    Given a task held because Google refused the key of the account "studio"
    When the user saves another key for "studio", the account checks signed in and the user presses "I signed in" on the card
    Then the task offers the same input again, on a new agy that got the new key
    And if Google refuses that key too, the task waits on the card again

  @id:refused-key-outlives-the-check
  Scenario: A check does not sign in again an account whose key Google refused
    Given the account "studio", "SignedOut" because Google refused its key, and no task that waits for it
    When the account is checked again with the same key, which agy accepts
    Then the account is still "SignedOut"
    And after the daemon restarts it is still "SignedOut"
    And once another key is saved, the next check that agy accepts reads it "SignedIn"
