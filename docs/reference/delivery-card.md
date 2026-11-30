# The delivery card

How the card of a final delivery shows its specs. The specs under `specs/delivery-card/` are the
source of truth; where this page disagrees with one, the spec wins.

## Summary first, scenarios folded
<!-- section: delivery-card.overview explains: delivery-card.order, delivery-card.scenario-state, delivery-card.boundary, boundary:delivery-card -->

The reviewer first reads what changes for them, in the agent's own words, and only then how the
work was validated. So the card shows the delivery's content or its pull request before the
section "Specs", and the plan's points after it.

Inside "Specs" every scenario starts folded: its title and one state. "Validado" means a test
showed it and every validation is valid; "Por juicio" means a validator judged it, which is an
opinion, not a fact a test showed; "Sin validar" means something is missing or out of date;
"Validando ahora" means a validator is on it. Scenarios that are not validated come first. Steps,
tests and judgments open on a tap or a key. The card draws only what Alondra kept of the delivery,
never reading a worktree.

## Ignored files
<!-- section: delivery-card.ignored-files-overview explains: delivery-card.ignored-files -->

Files the project ignores never fill the card: one grey line at the end of "Specs" gives their
total. Files without a spec cannot reach the card, since such a delivery is refused. A delivery
recorded before ignored files were counted keeps showing the list it recorded.
