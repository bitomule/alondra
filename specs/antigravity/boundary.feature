@spec:antigravity.boundary
@decision:antigravity-reaches-google-through-agy
Feature: What the Antigravity integration depends on
  The integration runs Alondra nodes on Antigravity accounts. It reaches
  Google only through the "agy" binary: its version, its ACP server and its
  "/usage" report. It makes no call to Google of its own: the check of a Gemini
  API key against Google's public Gemini API, which the decision allows, is not
  built. Its host and the hook "agy" runs for it send what a node changed to the
  Alondra daemon on 127.0.0.1, for the change notice. How it reaches the rest of
  Alondra is said by the specs of its parts: its nodes in antigravity-nodes, its
  usage in antigravity-usage and its accounts on the screens in antigravity-apps.

  @id:reaches-google-only-through-agy @agent
  Scenario: Nothing in the integration calls a Google endpoint itself
    Criteria: the only programs it starts are "agy" (as "agy --version", "agy acp" and "agy -p /usage") and the Antigravity host
    Criteria: it makes no network call to Google itself
    Criteria: the only network call it makes itself is the change notice, sent to "/agents/edit-notice" of the Alondra daemon on 127.0.0.1
    Given the code of "antigravity" and of its parts: [[antigravity-accounts/accounts]], [[antigravity-apps/apps]], [[antigravity-host/host-opening]], [[antigravity-keys/key]], [[antigravity-nodes/nodes]], [[antigravity-permissions/permissions]], [[antigravity-sandbox/sandbox]], [[antigravity-sessions/sessions]], [[antigravity-turns/turns]], [[antigravity-usage/usage]] and the change notice its host sends
    When every process it starts and every network call it makes is listed
    Then the only programs it starts are "agy" (as "agy --version", "agy acp" and "agy -p /usage") and the Antigravity host
    And it makes no network call to Google itself
    And the only network call it makes itself is the change notice, sent to "/agents/edit-notice" of the Alondra daemon on 127.0.0.1
