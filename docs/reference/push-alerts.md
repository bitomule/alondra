# Alerts on the phone

How the notifications Alondra pushes to a phone behave.

## Which notifications replace each other
<!-- section: push-alerts.grouping-overview explains: push-alerts.grouping -->

When Alondra pushes a card again, the new notification replaces the earlier one. The grouping id
that does it is all the relay and Apple see of which card it is: it stays the same across restarts,
and every card, phone and Mac has its own.
