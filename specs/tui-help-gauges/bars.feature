@spec:tui-help-gauges.bars
Feature: The help shows the Mac's bars themselves
  The header has room for the Mac's bars only in a wide terminal, and may draw them without their
  names. The help shows each one with its name, its bar and what it reads now, so it identifies
  them at any width.

  @id:name-bar-and-reading @unit
  Scenario: Each bar of the Mac has its name, its bar and its reading
    Given the status holds the bars "RAM" at 0.75 reading "75%", "CPU" at 0.50 reading "50%" and "Disk" at 1.0 reading "23 GB free"
    When the help is shown in a terminal 120 columns wide
    Then it has the lines "RAM ▰▰▰▱ 75%", "CPU ▰▰▱▱ 50%" and "Disk ▰▰▰▰ 23 GB free" in that order, with single or more spaces after the name
    And the line after each says what it measures
    And no line of the section is wider than the help's box

  @id:says-when-the-header-shows-them @unit
  Scenario: The section says the header needs a wide terminal
    When the help is shown with the Mac's bars
    Then their section is titled "The Mac now (the header shows these bars when the terminal is wide enough)"
    And in Spanish "El Mac ahora (la cabecera muestra estas barras si el terminal es ancho)"

  @id:follows-the-status @unit
  Scenario: The help reads what the status reads now
    Given the help is open and "RAM" reads "75%"
    When the status changes "RAM" to 0.90 reading "90%"
    Then the next frame's help has the line "RAM ▰▰▰▰ 90%"

  @id:no-readings @unit
  Scenario: With no bars of the Mac there is no section for them
    Given the status holds no bar of the Mac
    When the help is shown
    Then it holds neither the section of the Mac's bars nor the names "RAM", "CPU" and "Disk"
