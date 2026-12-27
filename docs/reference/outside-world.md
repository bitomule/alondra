# The world outside the daemon

How the scenarios keep the daemon away from the real Mac, GitHub and the network. The specs under
`specs/outside-world/` are the source of truth; where this page disagrees with one, the spec wins.

## One door to the outside
<!-- section: outside-world.isolation-overview explains: outside-world.isolation, decision:the-daemon-reaches-outside-through-one-door -->

The daemon runs programs such as `gh`, `git` and `claude`, and connects to hosts, through a single
door. In production the door is open and changes nothing. A scenario closes it: it lets through the
commands the scenario plays itself, `git` on the repositories the scenario made in its temporary
folder, and the loopback. Anything else is refused and the scenario fails with a leak that names
the program or the host. A guard reads the daemon's production code and names any place that runs a
program or opens a connection without the door. The processes a scenario starts end with it, also
when a check fails or the scenario panics halfway.
