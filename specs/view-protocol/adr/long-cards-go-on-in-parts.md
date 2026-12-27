+++
title = "A card too large for one answer goes on in parts that its documents open"
component = "view-protocol"
+++

## Context

An answer to a client holds at most 744 KB, because the iPhone and the Mac get it whole and encrypted. A card over that was refused with 413 and the apps said they could not load it, so nobody could answer it. A first fix cut every card to 256 KB with a note, which hid text a decision needs. It was then replaced by cards that weigh little: a delivery keeps its whole summary and opens each spec apart, and a plan shows the summary of its specs. That removed the usual causes and also the only thing that stopped a large card from being refused, so a card with a plan of very many specs failed again, and a text of 744 KB to 1 MB, which Alondra accepts from an agent, still would.

## Decision

A card and every screen opened from it are divided, never refused and never cut. The first part is the card itself with all that fits; each further part is a screen of its own. The division is made in one place, on the screen as the client gets it, whatever its sections hold, so a new section needs nothing of its own. The link to a part goes in the section "Documents", which the iPhone, the Mac and the terminal already open, so apps that are not up to date open the parts too. A screen that fits is sent exactly as before.

## Consequences

Weighing the screen once more costs one more serialization when it is built, and nothing when it is served again from memory. A part is numbered, not kept: when the card changes, its parts are divided again, and one that no longer exists is not found. A paragraph of a further part cannot be commented in place.

## Confirmation

`view-protocol.large-cards` and `delivery-card.whole-card`.
