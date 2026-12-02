# Reviews by judgment

Two documents are kept true by a validator's judgment rather than by a test: the review of every
state machine and the inventory of what Alondra does to a Mac. The specs under
`specs/state-machines/` and `specs/mac-inventory/` are the source of truth.

## The state machines review
<!-- section: state-machines.review-overview explains: state-machines.review, state-machines.boundary -->

A change to the code that holds state (the domain, the engine, the daemon, the store, the providers,
the host, the relay) asks for two judgments. Every changed piece of state answers the seven questions
of `docs/architecture/state-machines-review.md`, each with the path and line that shows it, and any
finding the change introduces is fixed in the same change. And `docs/architecture/state-machines.md`
still says what the code of every touched machine does. The component owns those two documents and
lists the code as its inputs; it depends on no other component.

## The Mac inventory
<!-- section: mac-inventory.inventory-overview explains: mac-inventory.inventory, mac-inventory.boundary -->

`docs/on-your-mac.md` lists everything Alondra installs, launches, reads, writes or connects to on a
Mac. A change to a source that does any of that asks for two judgments: the inventory says what the
sources now do, with `README.md` and `INSTALL.md` in agreement, and the inputs of the component still
name every such source, new files included. The component owns the inventory alone and depends on
no other component.
