@spec:usage-hold.held-state
@decision:a-usage-hold-moves-when-waiting-loses-the-cache @bazel
Feature: A task held by a usage limit says which event lets it go on
  The state of a held task says what it waits for: the reset time the provider gave while that
  time is ahead, otherwise that its account has room again. The card of its hold never gives the
  hour: it always says that the tasks wait until the limit resets or the account has room again.
  Both name the provider the task runs on, and the account when the Mac has more than one account
  of that provider. Neither promises a retry Alondra no longer makes.

  @id:state-without-reset
  Scenario: A hold with no reset time says it goes on when the account has room
    Given a task held by Claude's usage limit with no reset time on a Mac with one Claude account
    When its state is read in Spanish
    Then it reads "Límite de Claude · sigue cuando la cuenta tenga margen"
    And in English it reads "Claude limit · goes on when the account has room"

  @id:state-names-the-provider
  Scenario: A hold on another provider names that provider
    Given a task held by Codex's usage limit with no reset time on a Mac with one Codex account
    When its state is read in Spanish
    Then it reads "Límite de Codex · sigue cuando la cuenta tenga margen"
    And in English it reads "Codex limit · goes on when the account has room"

  @id:state-names-the-account
  Scenario: With several accounts of the provider the state names the held one
    Given a task held by the usage limit of the Claude account "Trabajo", with no reset time, on a Mac with two Claude accounts
    When its state is read in Spanish
    Then it reads "Límite de Claude (Trabajo) · sigue cuando la cuenta tenga margen"
    And in English it reads "Claude (Trabajo) limit · goes on when the account has room"

  @id:state-names-the-account-of-another-provider
  Scenario: With several accounts of another provider the state names that provider and the held account
    Given a task held by the usage limit of the Antigravity account "Casa", with no reset time, on a Mac with two Antigravity accounts and one Claude account
    When its state is read in Spanish
    Then it reads "Límite de Antigravity (Casa) · sigue cuando la cuenta tenga margen"
    And in English it reads "Antigravity (Casa) limit · goes on when the account has room"

  @id:state-with-reset-ahead
  Scenario: A reset time ahead is shown as the hour the limit ends
    Given a task held by Codex's usage limit with reset time 12:00, read at 11:00, on a Mac with one Codex account
    When its state is read in Spanish
    Then it reads "Límite de Codex hasta las 12:00"
    And in English it reads "Codex limit until 12:00"

  @id:state-after-reset-passed
  Scenario: Once the reset time passed and the limit still stands the state waits for room
    Given a task Claude refused again at 12:01 after its reset time 12:00, with no new reset time, on a Mac with one Claude account
    When its state is read in Spanish
    Then it reads "Límite de Claude · sigue cuando la cuenta tenga margen"

  @id:card-says-what-it-waits-for
  Scenario: The card of the hold says the tasks go on when the meter shows room
    Given one task held by Claude's usage limit on a Mac with one Claude account
    When the card of the hold is read in Spanish
    Then its explanation reads "Las tareas que van por Claude esperan a que se reinicie el límite o a que el medidor de uso diga que la cuenta vuelve a tener margen. Entonces Alondra prueba una; cuando Claude responda, siguen todas."
    And in English it reads "The tasks that run through Claude wait until the limit resets or the usage meter shows the account has room again. Alondra tries one then; when Claude answers, every waiting task goes on."

  @id:card-names-the-provider
  Scenario: The card of a hold on another provider says the same of that provider
    Given one task held by Codex's usage limit on a Mac with one Codex account
    When the card of the hold is read in Spanish
    Then its explanation reads "Las tareas que van por Codex esperan a que se reinicie el límite o a que el medidor de uso diga que la cuenta vuelve a tener margen. Entonces Alondra prueba una; cuando Codex responda, siguen todas."
    And in English it reads "The tasks that run through Codex wait until the limit resets or the usage meter shows the account has room again. Alondra tries one then; when Codex answers, every waiting task goes on."

  @id:card-without-the-hour
  Scenario: The card of a hold whose reset time is known says the same, without the hour
    Given one task held by Claude's usage limit with reset time 12:00, read at 11:00, on a Mac with one Claude account
    When the card of the hold is read in Spanish
    Then its explanation reads "Las tareas que van por Claude esperan a que se reinicie el límite o a que el medidor de uso diga que la cuenta vuelve a tener margen. Entonces Alondra prueba una; cuando Claude responda, siguen todas."
    And in English it reads "The tasks that run through Claude wait until the limit resets or the usage meter shows the account has room again. Alondra tries one then; when Claude answers, every waiting task goes on."

  @id:card-names-the-account
  Scenario: With several accounts of the provider the card names the held one
    Given one task held by the usage limit of the Claude account "Trabajo" on a Mac with two Claude accounts
    When the card of the hold is read in Spanish
    Then its explanation reads "Las tareas que van por Claude (Trabajo) esperan a que se reinicie el límite o a que el medidor de uso diga que la cuenta vuelve a tener margen. Entonces Alondra prueba una; cuando Claude responda, siguen todas."
    And in English it reads "The tasks that run through Claude (Trabajo) wait until the limit resets or the usage meter shows the account has room again. Alondra tries one then; when Claude answers, every waiting task goes on."
