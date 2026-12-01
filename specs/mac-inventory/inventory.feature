@spec:mac-inventory.inventory
Feature: The Mac inventory matches the code
  "docs/on-your-mac.md" tells a person exactly what Alondra does to their Mac. Whenever a source
  that installs or runs something changes, the validator reads it against the inventory, and checks
  that the inputs of "mac-inventory" still name every such source, new files included.

  @id:inventory-matches-the-code @judged
  Scenario: The inventory says what the sources do
    Given a commit that changes files the inputs of "mac-inventory" match
    When the changed sources are read against "docs/on-your-mac.md"
    Then the inventory lists every program they install or launch, every file they read, write or delete, every network connection or listener, every macOS permission, and every credential or environment value they hand over, each with the source paths it comes from
    And "README.md" and "INSTALL.md" say nothing the inventory contradicts

  @id:inputs-name-every-mac-surface @judged
  Scenario: The inputs name every source that acts on the Mac
    Given the files a commit adds or changes
    When each one that installs, launches, reads, writes or connects to something on the Mac is looked for in the inputs of "mac-inventory"
    Then every such file matches one of those inputs
