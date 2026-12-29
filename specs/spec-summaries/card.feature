@spec:spec-summaries.card
@decision:spec-cards-speak-plainly
Feature: A card about a change to specs reads as its plain summary
  The card that asks to approve a change to approved specs, or to accept a lasting decision, shows
  the author's summary: its headline as the title, its blocks drawn, why, and the technical note in
  one line. A plan that changes specs opens with the same summary. The files, their paths,
  boundaries and steps are only in the specs screen, one button away. The cards of a validation that
  did not pass name each scenario by its title and the title of its spec.

  @id:change-card @bazel
  Scenario: A change to approved specs reads as its summary
    Given a change to the approved specs of the task "GitHub reads" that changes "specs/github-reads/polling.feature" and "specs/github-reads/boundary.toml", whose summary is the one of "spec-summaries.summary/shape"
    When its card is built in English
    Then its title is "Alondra reads GitHub more often when many pull requests are open" and its need reads "Approve or answer the change to the specs of “GitHub reads”"
    And its body holds, in order: a table with the columns "Case", "Before" and "After" and the row "40 quiet pull requests" "4 calls an hour" "8 calls an hour"; the Mermaid diagram; "Why" followed by the why; and the technical note as one line
    And none of the paths of the changed files, none of their steps and none of the paths the boundary owns are in its body
    And its buttons are "Approve the change", "Keep the approved specs" and "See the specs"

  @id:spanish-words @bazel
  Scenario: The words Alondra adds follow the user's language
    Given the same change, with its summary written in Spanish
    When its card is built in Spanish
    Then its need reads «Aprueba o responde el cambio de las specs de «Lecturas de GitHub»», its table has the columns «Caso», «Antes» y «Después», its reason comes under «Por qué», and its buttons are «Aprobar el cambio», «Mantener las specs» y «Ver las specs»

  @id:no-file-sheets @bazel
  Scenario Outline: The change card holds the summary and no file
    Given the same change card
    When its view is built for a client that <client>
    Then it holds the summary and its buttons, no tab, no map, no section "Specs" and no spec sheet

    Examples:
      | client                      |
      | announces "spec_map"        |
      | announces "probata_map"     |
      | announces neither           |

  @id:plan-card @bazel
  Scenario: A plan opens with the summary of its specs
    Given a plan card whose task proposed specs with the summary of "spec-summaries.summary/shape"
    When its card is built in English
    Then before the plan it holds the headline, the before and after table, the diagram, why and the technical note, once in the whole card, and no path of its files

  @id:decision-card @bazel
  Scenario: A lasting decision reads as its summary
    Given a proposed decision "refund-what-is-left" of the task "Partial refunds" with a summary whose headline is "A refund never gives back more than what is left of the order"
    When its card is built in English
    Then its title is that headline, its body holds the summary's blocks and why, and its buttons are "Accept the decision", "Reject the decision" and "See the specs"
    And the decision's context, consequences and how it is checked are not in its body

  @id:old-change @bazel
  Scenario: A change without a summary reads as its reason and the titles it touches
    Given a change stored before summaries existed, with the reason "The scenario misses the retry", that changes the specs "Polling" and "Pull request reads"
    When its card is built in English
    Then its body holds "The scenario misses the retry" under "Why" and the line "Changes the specs “Polling” and “Pull request reads”"
    And no path of its files is in its body

  @id:validation-cards @bazel
  Scenario: A validation that did not pass names scenarios by their titles
    Given a validation sent back three times in which "github-reads.polling/quiet-prs", titled "Quiet pull requests" in the spec "Polling", fails
    When its card is built in English
    Then it lists "Quiet pull requests", in “Polling”: "fails", and the identifier "github-reads.polling/quiet-prs" is not in its body

  @id:reads-well @capture
  Scenario: The change card reads well in the terminal, the iPhone and the Mac
    Evidence: docs/captures/spec-summaries/*.png
    Criteria: someone who never saw the specs can tell from it what changes, from what to what, and why
    Criteria: the table and the diagram are drawn, and no text is cut off or overlaps
    Given the change card of "GitHub reads" with a before and after block, a Mermaid diagram and a technical note, before and after this change
    When it is captured in the terminal, on the iPhone and on the Mac, in Spanish and English, light and dark
    Then someone who never saw the specs can tell from it what changes, from what to what, and why
    And the table and the diagram are drawn, and no text is cut off or overlaps
