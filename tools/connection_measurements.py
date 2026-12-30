#!/usr/bin/env python3
# implements: phone-connection/measurements
"""Summarizes the connection measurements the iPhone or Mac app keeps (Settings > Connection
measurements > Share): per path, network and radio, how many requests, the median and p90 of the
answered ones, and how many failed. The live-updates wait (`changes`) is summarized apart. Then
the same per screen (home, card, an action), with the reasons the Mac refused with; then, for the
screens that opened, the median and p90 from the tap to the content on screen and of each part of
that wait, among the openings that had the part (files from before the parts have none); with
`--daemon-log`, beside the Mac's own view of the same screens from its `app request:` lines."""
import argparse
from collections import defaultdict
from datetime import datetime, timezone
import json
import re
import sys


def parse_time(value):
    moment = datetime.fromisoformat(value.replace("Z", "+00:00"))
    return moment if moment.tzinfo else moment.replace(tzinfo=timezone.utc)


def load(paths, since=None, until=None):
    rows = []
    for path in paths:
        with open(path, encoding="utf-8") as lines:
            for line in lines:
                line = line.strip()
                if not line:
                    continue
                try:
                    row = json.loads(line)
                except json.JSONDecodeError:
                    continue
                at = parse_time(row["at"])
                if (since and at < since) or (until and at >= until):
                    continue
                rows.append(row)
    return rows


def percentile(values, percent):
    if not values:
        return None
    rank = (percent * len(values) + 99) // 100
    return values[max(rank, 1) - 1]


# The live-updates wait and the time to open the iroh connection, each apart from requests.
GROUPS = {"changes": "wait", "connect": "connect"}
ORDER = {"request": 0, "connect": 1, "wait": 2}
OPENING = "screen"
PARTS = {"saved_read": "read saved", "find_mac": "find Mac", "dial": "dial", "hello": "hello", "first_byte": "first byte",
         "download": "download", "open": "open seal", "decode": "decode", "draw": "draw"}


def summarize(rows):
    groups = defaultdict(list)
    for row in rows:
        if row.get("outcome") == "cancelled" or row.get("kind") == OPENING:
            continue
        key = (GROUPS.get(row.get("kind"), ""), row.get("route") or "none", row.get("network", "other"), row.get("radio") or "")
        groups[key].append(row)
    summary = []
    for (kind, route, network, radio), group in groups.items():
        answered = sorted(row["ms"] for row in group if row["outcome"] in ("ok", "mac_error"))
        summary.append({
            "group": kind or "request", "route": route, "network": network, "radio": radio,
            "count": len(group), "failed": len(group) - len(answered),
            "median_ms": percentile(answered, 50), "p90_ms": percentile(answered, 90),
        })
    return sorted(summary, key=lambda g: (ORDER[g["group"]], -g["count"], g["route"], g["network"], g["radio"]))


def table(summary):
    header = ["", "route", "network", "radio", "requests", "failed", "median ms", "p90 ms"]
    lines = [[("" if g["group"] == "request" else g["group"]), g["route"], g["network"], g["radio"], str(g["count"]), str(g["failed"]),
              "-" if g["median_ms"] is None else str(g["median_ms"]), "-" if g["p90_ms"] is None else str(g["p90_ms"])]
             for g in summary]
    widths = [max(len(row[i]) for row in [header] + lines) for i in range(len(header))]
    return "\n".join("  ".join(cell.ljust(widths[i]) for i, cell in enumerate(row)).rstrip() for row in [header] + lines)


def screen_of(row):
    return row.get("screen") or row.get("kind") or "other"


def refusals(rows):
    counts = defaultdict(int)
    for row in rows:
        if row.get("outcome") == "mac_error":
            counts[f"{row.get('status')} {row.get('reason') or 'no reason'}"] += 1
    return ", ".join(f"{name} x{count}" for name, count in sorted(counts.items(), key=lambda item: -item[1]))


def by_screen(rows):
    """What the app saw per screen, route and network: requests, how many failed, median and
    p90 of the answered ones and why the Mac refused."""
    groups = defaultdict(list)
    for row in rows:
        if row.get("outcome") == "cancelled" or row.get("kind") in GROUPS or row.get("kind") == OPENING:
            continue
        groups[(screen_of(row), row.get("route") or "none", row.get("network", "other"))].append(row)
    summary = []
    for (screen, route, network), group in groups.items():
        answered = sorted(row["ms"] for row in group if row["outcome"] in ("ok", "mac_error"))
        summary.append({"screen": screen, "route": route, "network": network, "count": len(group),
                        "failed": len(group) - len(answered), "median_ms": percentile(answered, 50),
                        "p90_ms": percentile(answered, 90), "refused": refusals(group)})
    return sorted(summary, key=lambda g: (g["screen"], -g["count"], g["route"], g["network"]))


def openings(rows):
    """What each screen took to open, by where its content came from."""
    groups = defaultdict(list)
    for row in rows:
        if row.get("kind") == OPENING:
            groups[(screen_of(row), row.get("source") or "other")].append(row)

    def spread(values):
        values = sorted(values)
        return {"median_ms": percentile(values, 50), "p90_ms": percentile(values, 90)}

    summary = []
    for (screen, source), group in sorted(groups.items()):
        taken = {part: [row["parts"][part] for row in group if part in row.get("parts", {})] for part in PARTS}
        summary.append({"screen": screen, "from": source, "count": len(group), "total": spread(row["ms"] for row in group),
                        "parts": {part: spread(values) for part, values in taken.items() if values}})
    return summary


APP_REQUEST = re.compile(r"app request: (.*)$")


def daemon_rows(paths):
    """The `app request:` lines of the daemon's log, one row each."""
    rows = []
    for path in paths:
        with open(path, encoding="utf-8", errors="replace") as lines:
            for line in lines:
                if match := APP_REQUEST.search(line):
                    fields = dict(part.split("=", 1) for part in match.group(1).split() if "=" in part)
                    what = fields.get("what", "other")
                    rows.append({"screen": what.split(":", 1)[-1] if what.startswith("view:") else what,
                                 "route": fields.get("route", "none"), "status": int(fields.get("status", 0)),
                                 "total_ms": int(fields.get("total_ms", 0)), "wait_ms": int(fields.get("wait_ms", 0)),
                                 "response_bytes": int(fields.get("response_bytes", 0)),
                                 "reason": fields.get("reason")})
    return rows


def daemon_by_screen(rows):
    groups = defaultdict(list)
    for row in rows:
        groups[(row["screen"], row["route"])].append(row)
    summary = []
    for (screen, route), group in groups.items():
        totals = sorted(row["total_ms"] for row in group)
        waits = sorted(row["wait_ms"] for row in group)
        refused = defaultdict(int)
        for row in group:
            if row["status"] >= 400:
                refused[f"{row['status']} {row['reason'] or 'no reason'}"] += 1
        summary.append({"screen": screen, "route": route, "count": len(group),
                        "median_ms": percentile(totals, 50), "p90_ms": percentile(totals, 90),
                        "wait_median_ms": percentile(waits, 50),
                        "median_bytes": percentile(sorted(row["response_bytes"] for row in group), 50),
                        "refused": ", ".join(f"{name} x{count}" for name, count in sorted(refused.items(), key=lambda item: -item[1]))})
    return sorted(summary, key=lambda g: (g["screen"], -g["count"], g["route"]))


def render(header, lines):
    widths = [max(len(row[i]) for row in [header] + lines) for i in range(len(header))]
    return "\n".join("  ".join(cell.ljust(widths[i]) for i, cell in enumerate(row)).rstrip() for row in [header] + lines)


def number(value):
    return "-" if value is None else str(value)


def screen_table(summary):
    return render(["screen", "route", "network", "requests", "failed", "median ms", "p90 ms", "refused"],
                  [[g["screen"], g["route"], g["network"], str(g["count"]), str(g["failed"]), number(g["median_ms"]),
                    number(g["p90_ms"]), g["refused"]] for g in summary])


def opening_table(summary):
    def cell(spread):
        return "-" if spread is None else f"{spread['median_ms']}/{spread['p90_ms']}"
    parts = [part for part in PARTS if any(part in g["parts"] for g in summary)]
    return render(["screen", "from", "opened", "total"] + [PARTS[part] for part in parts],
                  [[g["screen"], g["from"], str(g["count"]), cell(g["total"])] + [cell(g["parts"].get(part)) for part in parts]
                   for g in summary])


def daemon_table(summary):
    return render(["screen", "route", "requests", "median ms", "p90 ms", "journal wait ms", "median bytes", "refused"],
                  [[g["screen"], g["route"], str(g["count"]), number(g["median_ms"]), number(g["p90_ms"]),
                    number(g["wait_median_ms"]), number(g["median_bytes"]), g["refused"]] for g in summary])


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("files", nargs="+", help="connection-measurements.jsonl files")
    parser.add_argument("--since", type=parse_time, help="ISO 8601 date or time, inclusive")
    parser.add_argument("--until", type=parse_time, help="ISO 8601 date or time, exclusive")
    parser.add_argument("--json", action="store_true", help="print the summary as JSON")
    parser.add_argument("--daemon-log", action="append", default=[], help="alondrad.log to summarize beside the app's view")
    args = parser.parse_args(argv)
    rows = load(args.files, args.since, args.until)
    summary, screens = summarize(rows), by_screen(rows)
    opened = openings(rows)
    daemon = daemon_by_screen(daemon_rows(args.daemon_log)) if args.daemon_log else None
    if args.json:
        print(json.dumps({"paths": summary, "screens": screens, "openings": opened, "daemon": daemon}, indent=2))
        return
    print(table(summary))
    print("\nPer screen, as the app saw it:")
    print(screen_table(screens))
    if opened:
        print("\nFrom the tap to the content on screen, median/p90 ms of the whole and of each part:")
        print(opening_table(opened))
    if daemon is not None:
        print("\nPer screen, as the Mac saw it:")
        print(daemon_table(daemon))


if __name__ == "__main__":
    sys.exit(main())
