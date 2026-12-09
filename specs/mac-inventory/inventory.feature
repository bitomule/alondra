@spec:mac-inventory.inventory
Feature: The Mac inventory is checked against the code
  "docs/on-your-mac.md" tells a person what Alondra does to their Mac. What a program can compare
  is compared by "tools/mac_inventory.py", offline, with the same answer for the same tree: the
  sources the document points to exist, every program the code launches is named in it, and the
  inputs of "mac-inventory" name every source that launches one. Nothing is judged: what the code
  reads, writes or connects to is not compared, so the document's account of it is as good as
  its authors keep it.

  @id:every-cited-source-exists
  Scenario: Every source the inventory points to exists
    Given the inventory links "../crates/cli/src/doctor/system.rs" on its line 40
    When the check runs
    Then it passes when the file exists
    And it fails naming the line and the path when the file does not exist, or when the link cites a line of it such as "system.rs:12"

  @id:every-launched-program-is-named
  Scenario: Every program the code launches is named in the inventory
    Given production code of a source in the inputs of "mac-inventory" that runs "Command::new(\"diskutil\")"
    When the check runs
    Then it passes when "diskutil" is named in the inventory in backticks, or listed with its reason in "tools/mac_inventory_exempt.tsv"
    And it fails naming the program and its source when it is in neither
    And a program only a test launches is left out

  @id:inputs-name-every-launching-source
  Scenario: The inputs name every source that launches a program
    Given a production source file of the repository that runs "Command::new"
    When the check runs
    Then it passes when the file matches one of the inputs of "mac-inventory", or is listed with its reason in "tools/mac_inventory_exempt.tsv"
    And it fails naming the file when it matches none
