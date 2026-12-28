@spec:merged-delivery.schedule-merge
Feature: Only the user chooses how the work of a schedule or a request merges
  How a pull request merges, after the user's review or automatically once its checks pass, is a
  setting of the user, with a general value and one for each project that needs another. A schedule
  the orchestrator creates or edits follows that setting, exactly as one the user creates without a
  choice of its own: the schedule stores no merge choice and each run reads the setting. The
  orchestrator cannot choose either value, not even the one the setting already has: naming one is
  refused and nothing is saved. An edit replaces the whole schedule, so a schedule the orchestrator
  edits follows the setting whatever it had before. In a request the orchestrator creates, automatic
  merge is refused too.

  @id:created-schedule-follows-the-setting @unit
  Scenario Outline: A schedule the orchestrator creates follows the user's setting for its project
    Given the user's general merge setting is "<general>" and the one for project "Parcel" is "<project>"
    When the orchestrator creates a schedule for "Parcel" without the option "pr"
    Then the answer is 201 and the stored schedule has no option "pr"
    And a run of the schedule resolves the merge to "<project>"
    And a schedule the user creates with the same draft resolves the merge to "<project>"

    Examples:
      | general    | project    |
      | review     | auto_merge |
      | auto_merge | review     |

  @id:edited-schedule-follows-the-setting @unit
  Scenario Outline: A schedule the orchestrator edits follows the user's setting for its project
    Given the user's merge setting for project "Parcel" is "<project>"
    And a schedule for "Parcel" stored with the option "pr" set to "<before>"
    When the orchestrator edits the schedule without the option "pr"
    Then the answer is 200 and the stored schedule has no option "pr"
    And a run of the schedule resolves the merge to "<project>"

    Examples:
      | project    | before     |
      | auto_merge | review     |
      | review     | auto_merge |

  @id:explicit-choice-is-refused @unit
  Scenario Outline: The orchestrator names a merge choice for a schedule
    Given the user's merge setting for project "Parcel" is "<project>"
    When the orchestrator creates a schedule for "Parcel", and edits a stored one, with the option "pr" set to "<asked>"
    Then each is refused with status 403 and code "forbidden"
    And the refusal says to leave "pr" out
    And no schedule is created and the stored one stays as it was

    Examples:
      | project    | asked      |
      | auto_merge | auto_merge |
      | auto_merge | review     |
      | review     | auto_merge |
      | review     | review     |

  @id:tool-offers-no-merge-choice @unit
  Scenario: The orchestrator's tool offers no merge choice
    Given the MCP server of the orchestrator
    When the orchestrator lists its tools
    Then the options of schedule_create are described with the example "effort: normal"
    And neither "pr:", "review" nor "auto_merge" appears in the schema of schedule_create

  @id:request-automatic-merge-is-refused @unit
  Scenario: The orchestrator asks for automatic merge in a request
    Given no request exists
    When the orchestrator creates a request with automatic merge
    Then it is refused with code "forbidden" and no request is stored
    And a request the user creates with automatic merge is stored with it
