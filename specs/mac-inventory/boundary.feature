@spec:mac-inventory.boundary
@decision:component-boundaries
Feature: What the Mac inventory may reach
  "mac-inventory" owns "docs/on-your-mac.md", the list of everything Alondra installs, runs, reads,
  writes or connects to on a Mac. It runs no code: the sources that install or run something on
  the Mac, "README.md" and "INSTALL.md" are its inputs, so a change to any of them asks for the
  inventory to be checked again.

  @id:depends-on-no-component @boundary:dependencies @judged
  Scenario: The inventory depends on no other component
    Given the boundary of "mac-inventory"
    When the components it depends on are listed
    Then the list is empty
