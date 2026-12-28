@spec:spec-decisions.undrafted-spec-change
Feature: A requested change of specs always has an author to draft it, or it is dropped
  In a task in stages, a change of the specs the implementer asks for waits for an author to
  draft it: the author working on the task now, or the one the task hands over to for that
  change. While it waits, the task's delivery is refused with "spec_change_open". If no author
  is left to draft it (the author presented a new plan instead and the user approved it, or an
  older release lost the handover), nobody can ever settle it, so it is dropped as rejected with
  the reason, the delivery is no longer held by it, and the implementer may ask for a change of
  the specs again. Alondra checks this after every command it runs, so a task an older release
  left stuck is freed by the first command after the update. A change the author already drafted
  is still decided only by the user on its card, and the agent of a task without stages drafts
  its own changes, so neither is ever dropped this way.

  @id:approved-plan-drops-the-request @unit
  Scenario: The user approves a new plan of the author instead of the change
    Given a task in stages whose implementer asked for the change of the specs "a1"
    And whose author, started to draft "a1", presented a new plan instead
    When the user approves that plan
    Then the change "a1" is rejected with the reason "Nobody is left to draft it: it was dropped"
    And the implementer that takes the task over is not refused with "spec_change_open" when it delivers its pull request

  @id:stuck-request-freed-after-update @unit
  Scenario: A task an older release left with a change nobody drafts
    Given a task in stages whose implementer works while the change of the specs "a1" waits for a draft
    And the task hands over to no author for "a1"
    When Alondra runs its next command, about any task
    Then the change "a1" is rejected with the reason "Nobody is left to draft it: it was dropped"
    And the implementer may ask for a change of the specs again, which opens as "a2" and hands the task over to an author

  @id:request-with-its-author-waits @unit
  Scenario Outline: A change whose author drafts it keeps holding the delivery
    Given a task in stages whose implementer asked for the change of the specs "a1"
    And <author>
    When Alondra runs its next command
    Then the change "a1" still waits for its draft
    And a delivery of the task is refused with "spec_change_open"

    Examples:
      | author                                         |
      | the task hands over to an author to draft "a1" |
      | the author that drafts "a1" works on the task  |

  @id:own-request-without-stages-waits @unit
  Scenario: The agent of a task without stages drafts its own change
    Given a task without stages whose agent asked for the change of the specs "a1"
    When Alondra runs its next command
    Then the change "a1" still waits for the agent's draft
