@spec:delivery-card.agent-actions
@decision:the-user-presses-and-the-agent-acts
Feature: A delivery offers buttons its agent defines
  An agent that delivers may offer up to three buttons of its own, such as "Install on my iPhone",
  each with a sentence that says what it will do. Pressing one asks that same agent to do it on the
  delivered commit. The delivery stays open: a press neither accepts it nor sends it back. The card
  says whether the action waits, runs, is done or failed and why, and the user gets a notice when it
  ends. Without buttons the card is the one it was.

  @bazel
  Scenario: A final result carries its buttons
    Given a task in progress whose agent has an open pull request ready
    When it calls "present_result" with "is_final" true and "actions" holding {"id": "install", "label": "Install on my iPhone", "does": "Builds this commit and installs it on your iPhone", "reaches_others": false}
    Then the delivery is created and keeps that action with the commit it delivers

  @bazel
  Scenario Outline: The buttons keep their limits
    Given an agent whose "actions" <problem>
    When it calls "present_result"
    Then the call is refused with the code "actions_invalid" and the field "<field>", and no card is created

    Examples:
      | problem                                                 | field                     |
      | has 4 entries                                           | actions                   |
      | has two entries with the id "install"                   | actions[1].id             |
      | has a first entry with an empty "label"                 | actions[0].label          |
      | has a first entry whose "label" is 41 characters long   | actions[0].label          |
      | has a first entry with an empty "does"                  | actions[0].does           |
      | has a first entry whose "does" is 201 characters long   | actions[0].does           |
      | has a first entry without "reaches_others"              | actions[0].reaches_others |
      | goes in a progress notice, with "is_final" false        | actions                   |
      | goes in a result with "nothing_to_review" true          | actions                   |

  @bazel
  Scenario Outline: A delivery without buttons keeps the card it had
    Given a final result <answer>
    When its card is drawn for the TUI, the iPhone and the Mac
    Then the card has no section "agent_actions" and its other sections are the ones it had before

    Examples:
      | answer                                   |
      | with no "actions"                        |
      | with an empty list of actions            |
      | stored by an older version               |

  @bazel
  Scenario Outline: The card shows each button with what it does
    Given a delivery with <target>, one own decision and the action "Install on my iPhone"
    When its card is drawn in <language> for the TUI, the iPhone and the Mac
    Then the section right after "own_decisions" is "agent_actions", open, with the title "<title>"
    And it holds the button "Install on my iPhone" and the sentence that says what it does

    Examples:
      | target               | language | title                         |
      | a text               | English  | What the agent can do for you |
      | an open pull request | English  | What the agent can do for you |
      | an open pull request | Spanish  | Lo que el agente puede hacer  |

  @bazel
  Scenario: Each pull request of a delivery shows the same buttons
    Given a delivery of pull requests 2 and 3 with the action "install"
    When the user presses it on the card of pull request 2
    Then the cards of pull requests 2 and 3 both show that one run as "requested"

  @bazel
  Scenario: A press leaves the delivery open
    Given a delivery that waits for the user's review with the action "install"
    When the user presses it
    Then one run of "install" is "requested" and the task's state is "for_your_review"
    And the card stays in the inbox and offers the same buttons to accept it and to request changes, each enabled as before

  @bazel
  Scenario: The agent is told exactly what was pressed
    Given a delivery of the commit "c1" with the action "install"
    When the user presses it
    Then the agent that delivered receives one message with the id of the run, the label, the sentence and the commit "c1"
    And the message says that the press allows what the button says and nothing else, that merging and installing or restarting Alondra stay forbidden, and that the run ends with a call to "report_action"

  @bazel
  Scenario Outline: The message says whether publishing is allowed
    Given a delivery whose action declares "reaches_others" <declared>
    When the user presses it
    Then the message to its agent says "<permission>"

    Examples:
      | declared | permission                                                                                                     |
      | true     | The user confirmed that this reaches other people: publish or deploy only what the button says.                 |
      | false    | This button does not say it reaches other people: if it would publish or deploy, do not do it and report "failed". |

  @bazel
  Scenario Outline: A button that reaches other people asks before it starts
    Given a delivery whose action "Deploy to production" declares "reaches_others" true
    When its card is drawn in <language>
    Then its button carries a confirmation with the title "Deploy to production", the message "<message>" and the button "<button>"

    Examples:
      | language | message                                                                                     | button             |
      | English  | This reaches other people with work you have not accepted yet. It may not be possible to undo. | Do it              |
      | Spanish  | Esto llega a otras personas con un trabajo que aún no has aceptado. Puede que no se pueda deshacer. | Hacerlo          |

  @bazel
  Scenario Outline: One action runs at a time
    Given a delivery with the actions "install" and "open-web" whose run of "install" is "<state>"
    When its card is drawn in English
    Then both buttons are disabled with the reason "The agent is busy with “Install on my iPhone”"

    Examples:
      | state     |
      | requested |
      | running   |

  @bazel
  Scenario Outline: The same press twice starts one run
    Given a delivery with the action "install"
    When <presses>
    Then there is one run of "install" and its agent receives one message

    Examples:
      | presses                                                      |
      | one press arrives twice with the same command id             |
      | the iPhone and the Mac press it before either sees the other |

  @bazel
  Scenario: A finished action can be pressed again
    Given a delivery whose last run of "install" is "failed"
    When the user presses it again
    Then a second run of "install" is "requested" and the card shows that one

  @bazel
  Scenario Outline: A press reaches an agent that is not running
    Given a delivery with the action "install" whose agent <situation>
    When the user presses it
    Then the same session of that agent takes the run, which becomes "running"

    Examples:
      | situation                                                      |
      | rests with its program closed                                  |
      | rests while the other tasks fill every node slot               |

  @bazel
  Scenario: A press waits while the Mac has no room for the agent
    Given a delivery whose action "install" the user pressed while the Mac's memory holds new turns back
    When its card is drawn in English
    Then the action reads "Waiting for the agent to start" and the run is "requested"
    And once the memory allows a turn the same agent takes that run

  @bazel
  Scenario Outline: The agent reports how the action ended
    Given a run of "install" that is "running"
    When its agent calls "report_action" with that run, the outcome "<outcome>" and the text "<text>"
    Then the run is "<outcome>", and the card shows the text "<text>" beside the action
    And the task's state is "for_your_review"

    Examples:
      | outcome | text                                 |
      | done    | Installed. Open Quill on your iPhone |
      | failed  | Your iPhone is locked                |

  @bazel
  Scenario Outline: A report that does not fit is refused
    Given a run "r1" of "install" that is "<state>"
    When <call>
    Then the call is refused with the code "<code>" and the run stays "<state>"

    Examples:
      | state     | call                                                                    | code                |
      | done      | its agent reports "failed" for "r1"                                     | action_run_settled  |
      | withdrawn | its agent reports "done" for "r1"                                       | action_run_settled  |
      | running   | the agent of another task reports "done" for "r1"                       | action_run_unknown  |
      | running   | its agent reports "done" for "r1" with an empty text                    | action_text_invalid |
      | running   | its agent reports "failed" for "r1" with a text of 301 characters       | action_text_invalid |

  @bazel
  Scenario Outline: An action done on other code is not done
    Given a run on the delivered commit "c1" that is "running"
    When its agent reports "done" while its worktree has <change>
    Then the call is refused with the code "action_changed_code" and names the outcome "needs_change", and the run stays "running"

    Examples:
      | change                                  |
      | a commit after "c1"                     |
      | a tracked file with uncommitted changes |

  @bazel
  Scenario Outline: An action that needs a code change sends the work back
    Given <task> with a run of "install" that is "running"
    When its agent reports the outcome "needs_change" with the text "The build has no signing profile"
    Then the run is "withdrawn", the delivery leaves the inbox and the task's state is "running"
    And <who> receives that text with the order to make the change and deliver again

    Examples:
      | task                                                   | who                                  |
      | a task without stages                                  | the same session of the same agent   |
      | a task in stages whose validator delivered             | a new implementer                    |

  @bazel
  Scenario: The delivery after a code change starts with nothing pressed
    Given a run that ended with "needs_change"
    When the work is delivered again with the action "install"
    Then the new card offers "install" enabled with no run, and no agent receives a request to do it

  @bazel
  Scenario: An agent that ends its turn without reporting is reminded once
    Given a run that is "running"
    When its agent ends the turn without "report_action" and with nothing of its own running
    Then it receives one reminder to report that run, and the run stays "running"

  @bazel
  Scenario Outline: An agent that never reports leaves a failure
    Given a run that is "running" whose agent was reminded once
    When it ends the turn again without "report_action" and with nothing of its own running
    Then the run is "failed" and the card in <language> shows "<text>"

    Examples:
      | language | text                                                                             |
      | English  | The agent stopped without saying how it ended. Check it before pressing again.    |
      | Spanish  | El agente paró sin decir cómo acabó. Compruébalo antes de volver a pulsar.        |

  @bazel
  Scenario: An action the agent left running in the background is still running
    Given a run whose agent handed its build to "run_command" and ended the turn
    When the build is still running
    Then the run is "running" and the agent receives no reminder

  @bazel
  Scenario Outline: A cut never repeats an action
    Given a run that is "<state>" when <cut>
    When Alondra is running again
    Then the run is "<state>" and its agent receives <message>

    Examples:
      | state     | cut                              | message                                                                            |
      | requested | the daemon restarts              | the request once                                                                   |
      | running   | the daemon restarts              | one message to check what was already done, not to repeat it blindly, and to report  |
      | running   | the program of the agent dies    | one message to check what was already done, not to repeat it blindly, and to report  |

  @bazel
  Scenario Outline: Accepting while an action runs says so first
    Given a delivery whose run of "install" is "running"
    When its card is drawn in <language>
    Then the button that accepts it is enabled and its confirmation includes "<message>"

    Examples:
      | language | message                                                                      |
      | English  | “Install on my iPhone” has not finished. Accepting does not stop it.          |
      | Spanish  | «Install on my iPhone» no ha terminado. Aceptar no lo para.                   |

  @bazel
  Scenario: An accepted task closes after its action ends
    Given a run that is "running" on a delivery the user accepted and whose pull request merged
    When the agent reports "done"
    Then the agent is asked to clean up only after that report, and its worktree exists until then

  @bazel
  Scenario Outline: A button of a delivery that is gone does nothing
    Given a delivery with the action "install" that <gone>
    When a press on it arrives
    Then it is refused with the code "delivery_not_open", no run is created and no agent receives a message

    Examples:
      | gone                                |
      | the user accepted                   |
      | the user sent back for changes      |
      | a newer delivery replaced           |

  @bazel
  Scenario Outline: The phone is told when an action ends
    Given a delivery the phone was already told about, with a run that is "running", and nobody at the Mac
    When the run becomes "<state>" with the text "<text>"
    Then the phone receives one notification that sounds, with the title "<title>" and the text "<text>", and opening it shows the card of that delivery

    Examples:
      | state  | title                          | text                  |
      | done   | Done: Install on my iPhone     | Open Quill            |
      | failed | Failed: Install on my iPhone   | Your iPhone is locked |

  @bazel
  Scenario Outline: The notice of an action keeps the user's quiet
    Given a run that is "running"
    When <moment>
    Then <notice>

    Examples:
      | moment                                                       | notice                                                          |
      | it becomes "done" while the user was at the Mac a minute ago | the phone receives the notification without banner or sound     |
      | it becomes "withdrawn"                                       | the phone receives no notification about the action             |

  @bazel
  Scenario: The buttons are in the user's language
    Given a user whose language is Spanish
    When an agent calls "present_result" with one action and declares the language "en"
    Then the call is refused with the code "card_language_mismatch" naming the language "es"

  @agent
  Scenario: The guide says when to offer a button and what a press allows
    Criteria: it asks to offer a button only for something the agent can do on the delivered commit and that helps the user try or use the work, and never for accepting, merging or asking a question
    Criteria: it asks to declare "reaches_others" for whatever leaves the user's own devices, a TestFlight beta included, and to say it plainly in the button
    Criteria: it says a press allows what the button says and nothing else, and that installing or restarting Alondra stays forbidden
    Criteria: it says how a run ends, with "done", "failed" or "needs_change", and that a validator changes no code
    Criteria: it tells these buttons from "request_test", which holds the work until the user answers
    Given the skill "alondra" and the descriptions of the tools "present_result" and "report_action"
    When a person reads them
    Then they can tell when to offer a button, how to declare it and what to do when it is pressed

  @capture
  Scenario: The buttons read well in the terminal, the iPhone and the Mac
    Evidence: docs/captures/agent-actions/*.png
    Criteria: each button is told apart from the ones that accept the delivery or request changes, and its sentence is beside it
    Criteria: the states waiting, running, done and failed are told apart, with the text of the agent when it ended
    Criteria: no text is cut off or overlaps
    Given an invented delivery with two actions, in each state, and the confirmation of one that reaches other people
    When its card is captured in the terminal, on the iPhone and on the Mac, in Spanish and English, light and dark
    Then each button and its state are clear, and no text is cut off or overlaps
