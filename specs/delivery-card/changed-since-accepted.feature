@spec:delivery-card.changed-since-accepted
@decision:merge-queue/an-acceptance-is-of-what-changes-not-of-a-commit @bazel
Feature: The card of a pull request the user already accepted says what changed since
  A pull request the user accepted comes back on a new card only when something changed, as
  "merge-queue.standing-acceptance" says. That card says that the user already accepted it, what
  changed in the agent's words, and the facts Alondra read from git: how many files changed and how
  many of them are specs, and the files whose conflict with the base branch was resolved. Files the
  base branch alone changed, and derived files, are not counted. The agent sends its words in
  "changed_since_accepted" of "present_result", one entry per pull request.

  Scenario: A changed delivery without the agent's words is refused
    Given the user accepted pull request 7 of "owner/repo" at head "A", it went back to its node, and "src/refunds.rs" changed since
    When the node calls "present_result" for it with no "changed_since_accepted"
    Then the call is refused with the code "changed_since_accepted_required" and the field "changed_since_accepted"
    And the refusal names "owner/repo#7", "A" and "src/refunds.rs"
    And no card is created

  Scenario Outline: The agent's words keep their limits
    Given pull request 7 of "owner/repo" changed since the user accepted it
    When the node calls "present_result" with a "changed_since_accepted" whose entry <problem>
    Then the call is refused with the code "changed_since_accepted_invalid" and the field "<field>", and no card is created

    Examples:
      | problem                                        | field                                   |
      | has an empty "what"                            | changed_since_accepted[0].what          |
      | has a "what" of 201 characters                 | changed_since_accepted[0].what          |
      | has a "what" of two lines                      | changed_since_accepted[0].what          |
      | names a pull request the delivery does not have | changed_since_accepted[0].pull_request |

  Scenario Outline: Who needs no words
    Given <delivery>
    When it is presented with no "changed_since_accepted"
    Then it is accepted

    Examples:
      | delivery                                                                                  |
      | a pull request the user never accepted                                                    |
      | an accepted pull request in which nothing changed                                         |
      | an accepted pull request whose change cannot be compared                                  |
      | an accepted pull request that changed, delivered by an agent whose tools lack that field   |
      | an accepted pull request that changed, delivered by Alondra for an agent that stopped     |

  Scenario Outline: The card says it was accepted and what changed
    Given the user accepted pull request 7 and it was delivered again with <change>, and the agent says "<what>"
    When its card is drawn in <language> for the TUI, the iPhone and the Mac
    Then its first notice, drawn as a warning, reads "<first>"
    And the notice after it reads "<facts>"

    Examples:
      | change                                                                | what                              | language | first                                                                                             | facts                                                |
      | 3 files changed, 1 of them of specs                                   | El aviso sale también en el Mac   | Spanish  | Ya aceptaste la #7. Ha cambiado desde entonces: El aviso sale también en el Mac                    | 3 archivos cambiados, 1 de specs                      |
      | 3 files changed, 1 of them of specs                                   | The notice also shows on the Mac  | English  | You already accepted #7. It has changed since: The notice also shows on the Mac                    | 3 files changed, 1 of specs                          |
      | 1 file changed                                                        | Corrige el redondeo               | Spanish  | Ya aceptaste la #7. Ha cambiado desde entonces: Corrige el redondeo                                | 1 archivo cambiado                                   |
      | 1 file changed, "MODULE.bazel.lock", whose conflict with "main" was resolved | Junta las versiones de main | Spanish  | Ya aceptaste la #7. Ha cambiado desde entonces: Junta las versiones de main                        | 1 archivo cambiado. Conflicto con main resuelto en MODULE.bazel.lock |
      | 5 files changed, "a", "b", "c", "d" and "e", whose conflicts with "main" were resolved | Joins both changes | English | You already accepted #7. It has changed since: Joins both changes                                  | 5 files changed. Conflict with main resolved in a, b, c and 2 more |

  Scenario Outline: The card without the agent's words or without a comparison
    Given the user accepted pull request 7 and it was delivered again, and <missing>
    When its card is drawn in Spanish
    Then its first notice reads "<first>"

    Examples:
      | missing                                                    | first                                                                                       |
      | 2 files changed and the agent sent no words                | Ya aceptaste la #7. Ha cambiado desde entonces: 2 archivos cambiados                         |
      | what changed cannot be compared and the agent sent no words | Ya aceptaste la #7. Alondra no ha podido comprobar qué ha cambiado desde entonces            |

  Scenario: The notice stays until the user decides
    Given the card of pull request 7 says what changed since the user accepted it
    When the daemon restarts
    Then the card says the same
    And once the user accepts it again, no card of pull request 7 says it
