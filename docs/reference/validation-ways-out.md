# A round of validation that always has a way out

What happens when a validator brings its base into its branch, and when a round that could not run
already asked the user once. The specs under `specs/task-flow/` are the source of truth; where this
page disagrees with one, the spec wins.

## A round that always has a way out
<!-- section: validation-rounds.validation-ways-out-overview explains: validation-rounds.validation-ways-out -->

A validator may bring its base into its branch, with a merge that changes nothing else, to clear
what keeps its pull request from merging. Its commit then differs from the one the implementer
handed over only by files that came from the base and by the ledgers, which is exactly what its
delivery already accepts. The round follows that commit: Alondra reads the fingerprint of each
validation the validator records there, so the ledger it writes on the merged commit is the one
it recorded, and the delivery goes through. The commit the implementer handed over stays the one
the delivery compares with, so a commit that changes anything else is never followed and is
refused at delivery as code the validator did not receive.

When two validators in a row cannot run all of a round, a card asks the user how the task goes
on. That card holds the round only while it waits. Once the user answered it, a validator that
again cannot run all of the round ends it as blocked, and an implementer takes the work with its
findings, instead of being refused because a card of that round already exists.

A round holds a delivery only while someone is on it: a validator working on it, or a change of
role to a validator that is still pending. In a task without stages the agent is its own
validator, so a round it ended before running all of it waits for nobody: once the spec engine
lists nothing to validate on its commit, its delivery goes through. The same holds for a round an
earlier build stored waiting for a validator that will never start. Either way the delivered
commit is still judged by what the spec engine lists on it and by the ledger entries a validator
recorded, so nothing unvalidated slips through.

A delivery always carries an interaction id its agent has not used. A stored card, withdrawn or
not, keeps its id, and sending it again is answered as already recorded without reading the commit
again; so a new result sent under the id of an earlier delivery would stay unread on every send.
Alondra refuses it at once, saying that the id is used and that a new one presents the result.
