#!/usr/bin/env python3
"""Snoozed cards come back on their own, through a sandbox daemon that restarts.

A node puts three questions in front of the user. While the daemon is stopped, one of them is
snoozed until a minute ago, one until a few seconds from the restart and one until tomorrow. The
daemon brings the due one back as it starts and the other when its hour comes, each with the notice
the user asked for, and leaves the third snoozed. The evidence is the daemon's log and the queue the
phone reads.

  tools/e2e_snooze_clock.py <alondrad> <alondra> <alondra-relay> <alondra-sandbox>
"""

import argparse
import os
import signal
import sqlite3
import subprocess
import sys
import time
import urllib.request

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from e2e_cards import TIMEOUT, Node, Phone, Sandbox  # noqa: E402

DUE, SOON, TOMORROW = "snooze-due", "snooze-soon", "snooze-tomorrow"
SOON_AFTER_RESTART_MS = 8_000
RETURNED = "snoozed cards came back"


def log_of(sandbox):
    return open(os.path.join(sandbox.home, "alondrad.log")).read()


def notices(sandbox, card):
    return [line for line in log_of(sandbox).splitlines() if f"push for card {card}:" in line]


def until(what, condition, seconds=TIMEOUT):
    deadline = time.time() + seconds
    while time.time() < deadline:
        if condition():
            return
        time.sleep(0.25)
    raise AssertionError(what)


def stop_daemon(sandbox):
    pid_file = os.path.join(sandbox.home, "alondrad.pid")
    pid = int(open(pid_file).read())
    os.kill(pid, signal.SIGTERM)

    def gone():
        try:
            os.kill(pid, 0)
        except ProcessLookupError:
            return True
        return False

    until("the daemon never stopped", gone)


def start_daemon(sandbox):
    log = open(os.path.join(sandbox.home, "alondrad.log"), "a")
    daemon = subprocess.Popen([os.path.join(sandbox.home, "start")], stdout=log, stderr=log, start_new_session=True)
    with open(os.path.join(sandbox.home, "alondrad.pid"), "w") as pid_file:
        pid_file.write(str(daemon.pid))
    port = sandbox.config["macs"][0]["port"]

    def answering():
        try:
            urllib.request.urlopen(f"http://127.0.0.1:{port}/daemon", timeout=2).close()
            return True
        except OSError:
            return False

    until("the daemon never answered after restarting", answering)


def snooze_while_stopped(sandbox, hours):
    with sqlite3.connect(os.path.join(sandbox.home, "domain.db"), timeout=30) as database:
        for card, until_ms in hours.items():
            changed = database.execute("UPDATE interactions SET snoozed_until = ? WHERE id = ?", (until_ms, card)).rowcount
            assert changed == 1, f"{card} is not in the store"


def waiting(phone):
    ids, _home = phone.queue()
    return {card: any(card in shown for shown in ids) for card in (DUE, SOON, TOMORROW)}


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("binaries", nargs="+")
    args = parser.parse_args()
    signal.signal(signal.SIGTERM, lambda signum, _frame: sys.exit(128 + signum))
    sandbox = Sandbox(args.binaries, int(os.environ.get("SANDBOX_PORT", "47990")))
    node = None
    try:
        node = Node(sandbox)
        node.call(*((tool, {**arguments, "language": "en"})
                     for tool, arguments in (node.ask(card, f"Choose for {card}", ["yes", "no"]) for card in (DUE, SOON, TOMORROW))))
        for card in (DUE, SOON, TOMORROW):
            until(f"{card} never reached the user", lambda card=card: notices(sandbox, card))
        node.stop()
        stop_daemon(sandbox)
        now = int(time.time() * 1000)
        restarted = now
        snooze_while_stopped(sandbox, {DUE: now - 60_000, SOON: restarted + SOON_AFTER_RESTART_MS, TOMORROW: now + 86_400_000})
        start_daemon(sandbox)
        phone = Phone(sandbox)

        until("the due card never came back as the daemon started", lambda: RETURNED in log_of(sandbox))
        shown = waiting(phone)
        assert shown[DUE] and not shown[SOON] and not shown[TOMORROW], f"after the start the queue holds {shown}"
        assert len(notices(sandbox, DUE)) == 2, f"the due card's notices: {notices(sandbox, DUE)}"
        print(f"ok: the card due while the daemon was stopped came back as it started: {notices(sandbox, DUE)[-1]}", file=sys.stderr, flush=True)

        until("the second card never came back at its hour", lambda: len(notices(sandbox, SOON)) == 2)
        shown = waiting(phone)
        assert shown[DUE] and shown[SOON] and not shown[TOMORROW], f"at its hour the queue holds {shown}"
        print(f"ok: the second card came back at its hour: {notices(sandbox, SOON)[-1]}", file=sys.stderr, flush=True)

        assert len(notices(sandbox, TOMORROW)) == 1, "the card snoozed until tomorrow sounded again"
        assert len(notices(sandbox, DUE)) == 2, "the first card sounded again"
        print("e2e snooze clock: due cards come back at start and at their hour, once each; tomorrow's stays snoozed.")
    except BaseException:
        print("".join(log_of(sandbox).splitlines(keepends=True)[-40:]), file=sys.stderr, flush=True)
        raise
    finally:
        if node:
            node.stop()
        sandbox.stop()


if __name__ == "__main__":
    main()
