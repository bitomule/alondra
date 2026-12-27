+++
title = "The daemon reaches the world outside its process through one door"
component = "outside-world"
+++

## Context

The scenarios run the whole daemon against stand-ins of the Mac, GitHub and the providers. Each stand-in replaced one port, so any code that ran a program or opened a connection on its own reached the real one, and nothing said so: a scenario that let an hour pass after a merge asked the real GitHub for the account's open pull requests.

## Decision

The production code of the daemon's crates runs programs and reaches hosts only through one door. Production leaves it open. A scenario closes it: what its world does not hold is refused and written down, and the scenario fails naming it. A guard refuses code that goes around the door.

## Consequences

A new call to a program or a host works in production as before, and fails every scenario that reaches it until the scenario's world answers it. The launcher that starts the daemon is another program and stays outside this rule. The files that only changed the import of a command to go through the door are exempt: no rule of this component describes what they do.

## Confirmation

The rules of `outside-world`.
