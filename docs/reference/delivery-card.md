# The delivery card

How the card of a final delivery shows its specs. The specs under `specs/delivery-card/` are the
source of truth; where this page disagrees with one, the spec wins.

## Summary first, scenarios folded
<!-- section: delivery-card.overview explains: delivery-card.order, delivery-card.scenario-state, delivery-card.boundary, boundary:delivery-card -->

The reviewer first reads what changes for them, in the agent's own words, and only then how the
work was validated. So the card shows the delivery's content or its pull request before the
section "Specs", and the plan's points after it.

Inside an opened spec every scenario starts folded: its title and one state. "Validado" means a test
showed it and every validation is valid; "Por juicio" means a validator judged it, which is an
opinion, not a fact a test showed; "Sin validar" means something is missing or out of date;
"Validando ahora" means a validator is on it. Scenarios that are not validated come first. Steps,
tests and judgments open on a tap or a key. The card draws only what Alondra kept of the delivery,
never reading a worktree.

## What is folded
<!-- section: delivery-card.folded-overview explains: delivery-card.folded-parts -->

The specs are folded when every scenario is validated, and the points of the approved plan when
none is pending; a folded part says its result in its title. Where the report is kept and the
history are folded at the end.

## Ignored files
<!-- section: delivery-card.ignored-files-overview explains: delivery-card.ignored-files -->

Files the project ignores never fill the card: one grey line at the end of "Specs" gives their
total. Files without a spec cannot reach the card, since such a delivery is refused. A delivery
recorded before ignored files were counted keeps showing the list it recorded.

## A whole card, a light card
<!-- section: delivery-card.whole-card-overview explains: delivery-card.whole-card -->

The card of a delivery shows the summary its agent wrote for it, in full, and never the
description of its pull request: the summary says what changes, with the captures and what is not
done, and the pull request keeps its own text for GitHub. Nothing the reader sees is cut, and the
card never says it was shortened.

To stay small whatever the work, the section "Specs" holds one row per spec with its counts of
validated and not validated scenarios. Opening a row asks the daemon for that spec alone
(`delivery_spec:<card>:<spec>`), in the iPhone, the Mac and the terminal alike, and the whole
sheet with its scenarios and tests arrives then.

A card too heavy for one answer is not cut either: it goes on in further parts, each a screen the
section "Documents" opens (`delivery_spec:<key of the screen>:part-<number>`). The first part keeps
the title, the message, the buttons and as much as fits, and a section that goes on says in which
part.
