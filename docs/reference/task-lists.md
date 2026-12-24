# Task lists

How the Tasks list shows ended work, how search finds tasks, and how the terminal walks both.

## Delivered and Cancelled
<!-- section: task-lists.ended-work explains: task-lists.finished-sections, boundary:task-lists, task-lists.boundary, decision:finished-section-holds-delivered-work -->

Ended requests are split in two folded groups after Active. Delivered holds every request with
at least one delivered task, even when others were cancelled; Cancelled holds the requests whose
ended tasks were all cancelled and those withdrawn before they had a task. A request still at
work whose finished tasks fold away is placed by those finished tasks alone. Each group shows its
count while folded and opens 20 requests at a time. The request that ended last comes first: a
request ends when its last task last changed state, taken from the history the daemon already
keeps, and a request with no recorded change goes by when it was asked. Each row shows when the
request ended. The page with the most work, 20 requests of 15 tasks with long titles, stays
within the size a view may have on every client.

## Search
<!-- section: task-lists.search-overview explains: task-lists.search, tui-task-lists.search, decision:search-needs-three-letters-and-shows-fifty -->

Search looks for the text, in any case, in the title of every task, archived ones included, and
in the conversations of the nodes. It needs three letters: under that it searches nothing and
says «Escribe al menos 3 letras para buscar». It shows at most the 50 tasks that changed state
last, newest first, and when there are more its heading says so («Las 50 más recientes de 120
resultados»), so the user narrows the text instead of paging. In the terminal, / opens the search
line in Tasks; from three letters on the left list holds only the results with the first marked,
↑ and ↓ walk them while typing, and the detail shows the marked task. ⏎ or Esc closes the search
with that task selected in the Tasks list, opening its group and loading its page when needed; a
cleared task, which no list holds, stays in the detail while the list keeps its place.

## Pages and refused views in the terminal
<!-- section: tui-task-lists.terminal explains: tui-task-lists.pages, tui-task-lists.failed-views, tui-task-lists.boundary, boundary:tui-task-lists -->

An open group shows its first 20 requests. ↓ on the last loaded row loads the next page and moves
into it. G marks the last row of the list: when that row is in an open group, its pages left load
first; when the last group is folded, G marks its header and loads nothing. When the daemon
refuses a view, the status line shows the refusal once and the terminal asks for that view again
only when the user asks for it again, by retyping the search or folding and opening the group.
