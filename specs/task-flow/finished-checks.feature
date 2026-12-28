@spec:finished-checks.finished-checks
@decision:a-task-never-stands-still-with-nobody-on-it
Feature: The node is told when the checks of its pull request finish
  When the checks of an open pull request a task registered and has not presented to the user finish,
  the task's node is told: which ones failed, so it fixes them, or that they passed, so it delivers.
  It is told once each time the checks of a commit finish, and a restart of Alondra neither loses
  that nor repeats it. Failed means that a check its base requires failed, or that one failed and
  GitHub has not said which ones it requires; when only checks the base does not require failed, the
  node is told to deliver and which ones those are. The node is told when its task has nothing else
  in hand. While a turn or a command of it runs, while its validation is asked for or under way, or
  while the task waits for the user, for another task or for the Mac, the news is kept and goes with
  what ends that. News about a commit that is no longer the last one of its pull request, or about a
  pull request already presented, merged or closed, is dropped. So checks that fail only because the
  validator has not recorded its results yet wake nobody. A pull request with failed checks is never
  a card for the user: the task's row says it and that the node is fixing it.

  @id:failed-checks-wake-the-node @unit
  Scenario: The node is told which checks failed
    Given task "t-a" that owns a slot, whose node rests with nothing in hand and whose pull request "example/repo#7" is open and not presented
    When the checks of "example/repo#7" finish on commit "1a2b3c4" with "lint" and "unit" failed, both required by its base
    Then the node of "t-a" gets a turn with the line "The checks of your pull request example/repo#7 failed on 1a2b3c4: lint, unit. Fix them and push."
    And "t-a" counts as working in its own slot
    And that is not counted as a stop of the node
    And the user has no card about "t-a"

  @id:passed-checks-wake-the-node @unit
  Scenario Outline: The node is told that the checks passed and what to do next
    Given task "t-a" <stage>, whose node rests with nothing in hand and whose pull request "example/repo#7" is open and not presented
    When the checks of "example/repo#7" all pass on commit "1a2b3c4"
    Then the node of "t-a" gets a turn with the line "The checks of your pull request example/repo#7 passed on 1a2b3c4: <next>"

    Examples:
      | stage                                                               | next                                    |
      | without stages                                                      | present it with present_result.         |
      | in stages, whose implementer has not asked for validation of it yet | hand it over with ready_for_validation. |

  @id:optional-failure-delivers @unit
  Scenario: A failed check its base does not require does not hold the delivery
    Given task "t-a" without stages, whose node rests with nothing in hand and whose pull request "example/repo#7" is open and not presented
    When the checks of "example/repo#7" finish on commit "1a2b3c4" with only "coverage" failed, which its base does not require
    Then the node of "t-a" gets a turn with the line "The checks of your pull request example/repo#7 passed on 1a2b3c4: present it with present_result. Not required and failed: coverage."
    And the task's row does not say that its checks failed

  @id:validation-wakes-nobody @unit
  Scenario Outline: Checks that fail while the task is being validated wake nobody
    Given task "t-a" in stages whose pull request "example/repo#7" is open and not presented
    And <validation>
    When the checks of "example/repo#7" finish on commit "1a2b3c4" with "CI" failed
    Then no message about the checks reaches an agent of "t-a"
    And the task's row reads as it did before the checks finished
    And when the validator delivers "example/repo#7" to the user that news is dropped

    Examples:
      | validation                                                            |
      | its implementer asked for validation and no validator has started yet |
      | its validator checks the work and has not recorded every result       |

  @id:sent-back-carries-the-failure @unit
  Scenario: Work the validator sends back carries the checks that failed
    Given task "t-a" in stages whose validator checks commit "1a2b3c4" of "example/repo#7"
    And the checks of "example/repo#7" finished on "1a2b3c4" with "CI" failed
    When the validator sends the work back
    Then the first input of the implementer holds what the validator found and the line "The checks of your pull request example/repo#7 failed on 1a2b3c4: CI. Fix them and push."
    And no second turn is started for the checks

  @id:kept-while-busy-or-waiting @unit
  Scenario Outline: The news waits for what the task has in hand and goes with it
    Given task "t-a" whose pull request "example/repo#7" is open and not presented
    And <in hand>
    When the checks of "example/repo#7" finish on commit "1a2b3c4" with "lint" failed
    Then no host starts for "t-a" and it does not enter the queue because of it
    And when <end> its node is told once that "lint" failed on "1a2b3c4", in the same turn that reads what ended

    Examples:
      | in hand                                 | end                 |
      | its command "gh run watch 42" runs      | the command ends    |
      | its question card waits for the user    | the user answers    |
      | it waits for task "t-b"                 | "t-b" ends          |
      | the user paused it                      | the user resumes it |
      | its account's usage limit holds it      | the limit renews    |

  @id:told-after-the-running-turn @unit
  Scenario: Checks that finish during a turn are told when that turn ends
    Given task "t-a" whose node is in a turn and whose pull request "example/repo#7" is open and not presented
    When the checks of "example/repo#7" finish on commit "1a2b3c4" with "lint" failed
    And that turn ends with nothing else in hand and "1a2b3c4" still the last commit
    Then the node gets one turn, told that "lint" failed on "1a2b3c4"
    And the turn that ended is not counted as a stop

  @id:old-news-is-dropped @unit
  Scenario Outline: News that no longer holds is dropped
    Given task "t-a" that is owed the news that "lint" failed on commit "1a2b3c4" of "example/repo#7" while its node is in a turn
    When <change> before that turn ends
    Then the node is never told that "lint" failed on "1a2b3c4"

    Examples:
      | change                                         |
      | the node pushes commit "5d6e7f8" to it         |
      | the node presents "example/repo#7" to the user |
      | "example/repo#7" is merged on GitHub           |
      | "example/repo#7" is closed on GitHub           |

  @id:each-finish-told-once @unit
  Scenario: The same commit is told again only when its checks run and finish again
    Given task "t-a" whose node was told that "lint" failed on commit "1a2b3c4" of "example/repo#7"
    When Alondra reads "example/repo#7" 5 more times with nothing changed
    Then the node is told nothing more about its checks
    And when Alondra sees the checks of "1a2b3c4" run again and pass, the node is told once that they passed

  @id:several-pull-requests-one-turn @unit
  Scenario: Several pull requests of one task are told in one turn
    Given task "t-a" whose node is in a turn, with "example/repo#7" and "example/repo#8" open and not presented
    When the checks of #7 finish with "lint" failed and those of #8 all pass before that turn ends
    Then the node gets one turn with one line for each pull request

  @id:restart-neither-loses-nor-repeats @unit
  Scenario Outline: A restart neither loses the news nor repeats it
    Given task "t-a" whose pull request "example/repo#7" is open and not presented, and whose "lint" failed on commit "1a2b3c4"
    And <moment>
    When Alondra starts again
    Then the node of "t-a" is told <times> after the start that "lint" failed on "1a2b3c4"

    Examples:
      | moment                                                           | times   |
      | the checks finished while Alondra was stopped                    | once    |
      | Alondra stopped after reading it and before handing it to a host | once    |
      | Alondra stopped after the node took it in a turn that ended      | no time |

  @id:row-says-the-failure @unit
  Scenario Outline: The task's row says that the checks failed and who fixes them
    Given task "t-a" whose node was told that the checks of <pull requests> failed and <now>
    When the TUI, the iOS app and the Mac app show the row of "t-a"
    Then it reads "<spanish>" in Spanish and "<english>" in English

    Examples:
      | pull requests                         | now                     | spanish                                 | english                                     |
      | "example/repo#7"                      | works on it in a turn   | CI en rojo en #7 · el nodo lo arregla   | CI failing on #7 · its node is fixing it    |
      | "example/repo#7" and "example/repo#8" | works on them in a turn | CI en rojo en 2 PR · el nodo lo arregla | CI failing on 2 PRs · its node is fixing it |
      | "example/repo#7"                      | is in the queue         | CI en rojo en #7 · espera su turno      | CI failing on #7 · waits for its turn       |

  @id:row-stops-saying-it @unit
  Scenario Outline: The row stops saying it when it is no longer so
    Given task "t-a" whose row reads "CI en rojo en #7 · el nodo lo arregla"
    When <change>
    Then the row of "t-a" no longer says that the checks of #7 failed

    Examples:
      | change                                                        |
      | the node pushes a new commit to "example/repo#7"              |
      | Alondra sees the checks of the same commit run again and pass |
      | "example/repo#7" is presented to the user                     |
      | "example/repo#7" is merged or closed on GitHub                |
