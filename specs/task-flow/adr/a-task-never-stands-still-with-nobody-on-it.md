+++
title = "A task never stands still with nobody on it: a step of Alondra has a live owner, and finished checks wake the node"
component = "finished-checks"
+++

## Context

On 2026-12-23, with version 0.3.107, five tasks kept their slots between 3 and 7 hours without a turn or a build. They read as running with the reason "alondra_step" while no step of Alondra was under way: one had a pull request with every check passed and not delivered, three had pull requests whose checks had failed, some for days, and one had a change of agent no host ever took. Nothing in the domain said that checks had finished, although Alondra follows them until they do, and "alondra_step" was the reason left when no other one fitted, so it needed nobody behind it.

## Decision

A step of Alondra is a fact of the task that names the step and what takes it, and it exists only while that owner is alive. Its end, done or not, moves the task in the same transition: what is still owed goes to another host, or the node is woken once with what the task lacks. A task left with no step, no turn, no command, no wait and no case of the orchestrator is a state the task's state machine cannot build. No clock decides any of this: the end of the owner is the event, and a start of Alondra counts as the end of every owner that is not there any more. The deadline Alondra already has for handing an input to a host stays as it is, and no other one is added.

The finish of the checks of an open pull request that is not presented is a fact the task owes its node, kept with the commit and told once per finish. It waits for what the task has in hand: a turn, a command, its validation, the user, another task or a stop of the Mac or the account. While the task is being validated failed checks wake nobody, because a repository whose checks ask for the validator's results fails until they are recorded; Alondra never reads the output of a check to learn why it failed. Checks count as failed for the node by the same rule the merge uses: a required check failed, or GitHub has not said which ones are required. The user asked on 2026-12-23 that failed checks are fixed by the node and never become a card, and that the task's row says so.

## Consequences

A node hears of its checks without watching them, and a pull request with failed checks does not stay unnoticed. A node may be told of failed checks after its command ends instead of during it. A check run again on the same commit is noticed only when Alondra reads that pull request while the checks run, because a quiet pull request is not read again; a node that runs checks again watches them with a command. Tasks an earlier version left standing still go on at the first start after the update.

## Confirmation

`task-flow.finished-checks` and `task-flow.alondra-step`, above all `nobody-on-it-is-impossible`, a property test over generated histories.
