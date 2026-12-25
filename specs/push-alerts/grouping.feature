@spec:push-alerts.grouping
Feature: Which notifications replace each other
  A card pushed again to a phone replaces its earlier notification instead of adding one. The
  grouping id that does it, which the relay and Apple see, belongs to one card, one Mac and one
  phone.

  @id:same-card-replaces @unit
  Scenario: The same card keeps its grouping id across restarts
    Given a card was pushed to a phone
    When the daemon restarts and pushes the same card to the same phone
    Then both pushes carry the same grouping id
    And the grouping id has at most 64 characters, all letters, digits, "-" or "_"

  @id:own-id-per-card-mac-phone @unit
  Scenario: Another card, phone or Mac gets another grouping id
    Given a card was pushed to a phone
    When the grouping id is made for another card, for another phone or by another Mac
    Then each of them differs from the first one
