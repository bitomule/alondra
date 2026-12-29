@spec:daemon-memory.hourly-line
@bazel
Feature: The log says every hour what the whole daemon takes
  The ceilings of the domain are measured by tests on an invented HOME. What a daemon takes on a
  Mac in use, after hours of work, shows only in the daemon itself, so it writes it in its own log
  against a ceiling of 512 MB for the whole process.

  Scenario: The log gives the memory of the daemon at its start and every hour
    Given a daemon charged 240 MB at its start and 513 MB an hour later, with 150 MB in use and a peak of 700 MB
    And a domain read from disk once at the start and 3 more times in that hour
    When the daemon runs for one hour
    Then the log holds "daemon memory: 240 MB, within its ceiling of 512 MB (150 MB in use, peak 700 MB); whole domain read from disk 1 time since the last line"
    And one hour later it holds "daemon memory: 513 MB, over its ceiling of 512 MB (150 MB in use, peak 700 MB); whole domain read from disk 3 times since the last line"

  Scenario: The memory it gives is the one macOS charges the process
    Given a process that allocates 64 MB, fills them and then frees them
    When its memory is read before, while it holds them and after
    Then the bytes in use rise by at least 57 MB while it holds them and fall by at least 57 MB after
    And the bytes charged while it holds them are at least 64 MB
    And the peak read after is at least the bytes charged while it held them
