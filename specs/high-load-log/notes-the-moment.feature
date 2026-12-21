@spec:high-load-log.notes-the-moment
Feature: What ran when the Mac choked is kept
  Once the load passes the number of cores, or the memory held compressed passes a quarter of the
  Mac's memory, the daemon notes once a minute the load, the swap, the compressed memory, the
  simulators booted and the names of the fifteen programs using the most CPU. It notes only the
  names, never the arguments, so the number of nodes can be decided with data.

  @id:notes-the-moment @unit
  Scenario: A high load is noted once a minute and a calm Mac notes nothing
    Given a Mac whose memory held compressed is past a quarter of its memory
    When the daemon samples it several times within a minute
    Then one line is noted for that minute with the swap, the compressed memory and the simulators booted
    And it names the fifteen busiest programs and no arguments
    And a calm Mac notes nothing
