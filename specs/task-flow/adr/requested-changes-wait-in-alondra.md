+++
title = "Changes asked for on a card's specs wait in Alondra until they are sent together"
component = "requested-changes"
+++

## Context

The user reviews a plan or a delivery element by element: a component, a spec, a scenario, a decision, a passage of the text. Asking the agent for a change meant writing one text for the whole card, or commenting blocks in the terminal's reader, where the comments lived only in that open terminal and were lost when it closed. The other clients could not see them.

## Decision

A change asked for on an element of a waiting plan or final delivery is kept by Alondra with the task, tied to the element by its Probata reference and its title, until the user sends all of them together as the card's request for changes, or drops them by approving after being asked. A new plan of the same task keeps them; one whose element is gone stays, marked. They are sent once, in one answer, each with what it is about.

Taking a final delivery as good follows the same rule: accepting it, merging any of its pull requests or approving the plan it carries asks first. A change is tied to an element and not to a pull request, so every pull request asks while changes wait, and dropping them on one drops them for all. Alondra does not merge on its own while changes wait. A pull request merged on GitHub leaves nobody to ask: the changes still waiting are dropped when the task ends.

## Consequences

Requested changes survive closing the terminal and a restart of the daemon, and every client that draws the map sees the same ones. Approving a plan, or taking a final delivery as good, with changes unsent asks first in every client, and Alondra refuses it from one that does not say to drop them. A forgotten change holds an automatic merge until the user sends or removes it. A task holds at most 100 waiting changes of at most 4,000 characters each. The task gains a small piece of stored state, read as empty from what was stored before it.

## Confirmation

`task-flow.requested-changes` and `task-specs-screen.requested-changes`.
