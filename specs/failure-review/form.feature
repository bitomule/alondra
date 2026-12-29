@spec:failure-review.form @bazel
Feature: The review of repeated failures is a schedule that comes filled in
  Schedules offers the review ready to save: its mission, every Monday at 9:00 and no project yet.
  Nothing runs until the user chooses a project and saves. From then on it is a schedule like any
  other, edited, paused, run and deleted in the same places.

  Scenario Outline: Schedules offers it
    Given <schedules> schedules
    When the user opens Schedules in <language>
    Then it offers "<title>" with the line "<line>"
    And no schedule was created

    Examples:
      | schedules | language | title                      | line                                                            |
      | 0         | English  | Review repeated failures   | Suggests better instructions for the agents of a project        |
      | 2         | English  | Review repeated failures   | Suggests better instructions for the agents of a project        |
      | 0         | Spanish  | Repaso de fallos repetidos | Propone mejoras a las instrucciones de los agentes de un proyecto |

  Scenario Outline: Each app opens the form from Schedules
    Given Schedules without any schedule in <app>
    When the user chooses the review of repeated failures
    Then the form of a new schedule opens with its name, its mission, "Weekly", "Monday" and "09:00"

    Examples:
      | app          |
      | the terminal |
      | the iPhone   |
      | the Mac      |

  Scenario Outline: The form comes filled in
    Given the user's merge setting for the project "shop" is "auto_merge"
    When the form of the review is opened in <language> and the project "shop" is chosen
    Then its name is "<title>" and its mission names the guide "failure-review"
    And it repeats weekly, on Monday, at "09:00", and it is active
    And its pull requests are set to "review"

    Examples:
      | language | title                      |
      | English  | Review repeated failures   |
      | Spanish  | Repaso de fallos repetidos |

  Scenario Outline: What the user already wrote stays when the project is chosen
    Given the form of the review open in <app> with the time changed to "18:30"
    When the project "shop" is chosen
    Then the time is "18:30", the mission is the one it came with and pull requests are set to "review"

    Examples:
      | app          |
      | the terminal |
      | the iPhone   |
      | the Mac      |

  Scenario: It needs a project
    Given the form of the review without a project
    When it is saved
    Then it is refused on the field "project" with "Choose the project to review"
    And no schedule was created

  Scenario: Saved, it is one more schedule
    Given the form of the review with the project "shop"
    When it is saved
    Then there is 1 schedule, of "shop", weekly on Monday at 09:00, whose next run is the next Monday at 09:00
    And Schedules still offers the review, for another project
