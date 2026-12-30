+++
title = "The default distribution spends first the quota that would be lost first"
component = "account-usage"
+++

## Context

The default distribution compared accounts only by the smallest percentage left of their windows. An account with 30 % of a week that ends tomorrow lost to one with 80 % of a week that ends in six days, and the 30 % was lost at the reset. The reset times were already read and stored. Earlier versions that looked only at the week sent every start to one account until its 5-hour window ran out while another had room, so the 5-hour window has to count too.

## Decision

An account's urgency is the share left of its week divided by the share of 7 days left until it resets, slowed down by its 5-hour window when that one is being spent faster than its time passes. The most urgent account takes the new work, whichever its provider. An account with less than 20 % of its 5 hours or less than 5 % of its week is passed over while another measured one has more. The two limits differ because the windows do: a single 20 % limit would leave the last fifth of every week unspent, which is the quota this decision is about.

The limits are chosen by judgement, not from a measurement of what a task spends. They are fixed: there is no setting for them. The fixed order the user can choose in Settings does not change.

## Consequences

Several starts in a row can go to the same account while its 5-hour window keeps its pace. An untouched account can wait while another one's week is about to end. Quota can still be lost when there is not enough work, or when the 5-hour window does not allow spending what is left in time.

## Confirmation

The tests of `account-usage/distribution` rank accounts with each example's percentages and reset times, on both sides of each limit, and rank the same accounts in the fixed order.
