# Reviews of state and of the Mac inventory

Two documents describe code that changes under them: the inventory of every state machine and the
inventory of what Alondra does to a Mac. Neither is judged: a test compares what a program can
compare. The specs under `specs/state-machines/` and `specs/mac-inventory/` are the source of truth.

## The state machines review
<!-- section: state-machines.review-overview explains: state-machines.review, state-machines.boundary -->

A change to the code that holds state (the domain, the engine, the daemon, the store, the providers,
the host, the relay) asks for one judgment: every changed piece of state answers the seven questions
of `docs/architecture/state-machines-review.md`, each with the file and symbol that show it, and any
finding the change introduces is fixed in the same change. `docs/architecture/state-machines.md` is
checked by `//tools:state_inventory_test`: its blocks say the same as the code, every file and symbol
it cites exists, and it cites no line number. The component owns those two documents and lists the
code as its inputs; it depends on no other component.

## The Mac inventory
<!-- section: mac-inventory.inventory-overview explains: mac-inventory.inventory, mac-inventory.boundary -->

`docs/on-your-mac.md` lists what Alondra installs, launches, reads, writes or connects to on a Mac.
`//tools:mac_inventory_test` checks that every file it links exists, that every program the code
launches is named in it, and that the inputs of the component name every source that launches one.
What the code reads, writes or connects to is not compared. The component owns the inventory alone
and depends on no other component.
