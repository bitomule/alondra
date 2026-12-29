#!/usr/bin/env python3
"""The summary a person reads from shared connection measurements, from a sample file."""
import importlib.util
import io
import json
import os
from contextlib import redirect_stdout
from pathlib import Path
import tempfile
import unittest

module_path = Path(__file__).resolve().parents[1] / "connection_measurements.py"
spec = importlib.util.spec_from_file_location("connection_measurements", module_path)
measurements = importlib.util.module_from_spec(spec)
spec.loader.exec_module(measurements)


def row(ms, route="relay", network="cellular", radio="NR", outcome="ok", kind="views", at="2026-10-15T10:00:00Z",
        screen=None, status=None, reason=None):
    line = {"at": at, "mac": "a1b2c3", "operation": "perform", "method": "GET", "kind": kind,
            "ms": ms, "network": network, "outcome": outcome}
    if route:
        line["route"] = route
    if radio:
        line["radio"] = radio
    if screen:
        line["screen"] = screen
    if status:
        line["status"] = status
    if reason:
        line["reason"] = reason
    return line


class ConnectionMeasurementsTest(unittest.TestCase):
    def setUp(self):
        self.directory = tempfile.TemporaryDirectory(dir=os.environ.get("TEST_TMPDIR"))
        self.addCleanup(self.directory.cleanup)

    def write(self, rows):
        path = Path(self.directory.name) / "connection-measurements.jsonl"
        path.write_text("".join(json.dumps(r) + "\n" for r in rows) + "not json\n", encoding="utf-8")
        return str(path)

    def test_groups_by_path_network_and_radio_with_waits_and_connecting_apart(self):
        path = self.write([row(ms) for ms in (40, 50, 60, 70, 500)]
                          + [row(9, route="localNetwork", network="wifi", radio=None)]
                          + [row(0, route=None, outcome="failed")]
                          + [row(25000, kind="changes")]
                          + [row(700, route="direct", kind="connect")]
                          + [row(1, outcome="cancelled")])
        summary = measurements.summarize(measurements.load([path]))
        self.assertEqual([(g["group"], g["route"], g["network"]) for g in summary],
                         [("request", "relay", "cellular"), ("request", "localNetwork", "wifi"),
                          ("request", "none", "cellular"), ("connect", "direct", "cellular"),
                          ("wait", "relay", "cellular")])
        relay = summary[0]
        self.assertEqual((relay["count"], relay["failed"], relay["median_ms"], relay["p90_ms"]), (5, 0, 60, 500))
        self.assertEqual(summary[2]["failed"], 1)
        self.assertIsNone(summary[2]["median_ms"])

    def test_groups_per_screen_with_the_reasons_the_mac_refused_with(self):
        rows = [row(ms, screen="home") for ms in (100, 200, 300)] \
            + [row(900, screen="card", outcome="mac_error", status=413, reason="payload_too_large")] \
            + [row(60, screen="card")] + [row(5, kind="changes")]
        screens = measurements.by_screen(rows)
        self.assertEqual([(g["screen"], g["count"]) for g in screens], [("card", 2), ("home", 3)])
        card = screens[0]
        self.assertEqual(card["refused"], "413 payload_too_large x1")
        self.assertEqual(screens[1]["median_ms"], 200)
        self.assertIn("payload_too_large", measurements.screen_table(screens))

    # spec: phone-connection/measurements/a-screen-that-opens-leaves-the-time-of-each-part [unit]
    def test_shows_the_time_of_each_part_of_the_screens_that_opened(self):
        def opened(ms, source, **parts):
            return {**row(ms, kind="screen", screen="card"), "source": source, "parts": parts}
        rows = [opened(900, "mac", find_mac=100, dial=300, hello=90, first_byte=200, download=150, open=20, decode=10, draw=30),
                opened(300, "mac", first_byte=180, download=70, open=15, decode=10, draw=25),
                opened(40, "saved", saved_read=15, draw=25), row(290, screen="card")]
        saved, mac = sorted(measurements.openings(rows), key=lambda g: g["count"])
        self.assertEqual((saved["from"], saved["total"]["median_ms"], list(saved["parts"])), ("saved", 40, ["saved_read", "draw"]))
        self.assertEqual((mac["from"], mac["count"], mac["total"]), ("mac", 2, {"median_ms": 300, "p90_ms": 900}))
        self.assertEqual(mac["parts"]["dial"], {"median_ms": 300, "p90_ms": 300})
        self.assertEqual(mac["parts"]["first_byte"], {"median_ms": 180, "p90_ms": 200})
        self.assertEqual([g["count"] for g in measurements.by_screen(rows)], [1])
        self.assertEqual([g["count"] for g in measurements.summarize(rows)], [1])

        out = io.StringIO()
        with redirect_stdout(out):
            measurements.main([self.write(rows)])
        table = out.getvalue().split("each part:\n")[1].splitlines()
        self.assertEqual(table[1].split(), ["card", "mac", "2", "300/900", "-", "100/100", "300/300", "90/90", "180/200",
                                            "70/150", "15/20", "10/10", "25/30"])
        self.assertEqual(table[2].split()[:5], ["card", "saved", "1", "40/40", "15/15"])

    # spec: phone-connection/measurements/the-measurements-shared-before-are-still-read [unit]
    def test_a_file_from_before_the_parts_counts_its_requests_without_them(self):
        path = self.write([row(ms, screen="home") for ms in (80, 120, 400)])
        rows = measurements.load([path])
        home = measurements.by_screen(rows)[0]
        self.assertEqual((home["count"], home["median_ms"], home["p90_ms"]), (3, 120, 400))
        self.assertEqual(measurements.openings(rows), [])
        out = io.StringIO()
        with redirect_stdout(out):
            measurements.main([path])
        self.assertNotIn("each part", out.getvalue())

    def test_reads_the_daemons_own_view_of_each_screen(self):
        log = Path(self.directory.name) / "alondrad.log"
        log.write_text(
            "2026-10-15T10:00:00.000+02:00 alondrad: app request: what=view:home method=GET route=iroh_relay status=200 total_ms=40 wait_ms=2 request_bytes=300 response_bytes=9000\n"
            "2026-10-15T10:00:01.000+02:00 alondrad: app request: what=view:home method=GET route=iroh_relay status=200 total_ms=60 wait_ms=4 request_bytes=300 response_bytes=9000\n"
            "2026-10-15T10:00:02.000+02:00 alondrad: app request: what=view:card method=GET route=iroh_direct status=413 total_ms=300 wait_ms=0 request_bytes=300 response_bytes=200 reason=payload_too_large\n"
            "unrelated line\n", encoding="utf-8")
        summary = measurements.daemon_by_screen(measurements.daemon_rows([str(log)]))
        home = next(g for g in summary if g["screen"] == "home")
        self.assertEqual((home["count"], home["median_ms"], home["wait_median_ms"]), (2, 40, 2))
        card = next(g for g in summary if g["screen"] == "card")
        self.assertEqual((card["route"], card["refused"]), ("iroh_direct", "413 payload_too_large x1"))

    def test_keeps_only_the_dates_asked_for(self):
        path = self.write([row(10, at="2026-10-14T23:59:59Z"), row(20, at="2026-10-15T08:00:00Z"),
                           row(30, at="2026-10-16T00:00:00Z")])
        rows = measurements.load([path], measurements.parse_time("2026-10-15"), measurements.parse_time("2026-10-16"))
        self.assertEqual([r["ms"] for r in rows], [20])

    def test_prints_a_table(self):
        path = self.write([row(80), row(120, outcome="mac_error")])
        out = io.StringIO()
        with redirect_stdout(out):
            measurements.main([path])
        lines = out.getvalue().splitlines()
        self.assertEqual(lines[0].split(), ["route", "network", "radio", "requests", "failed", "median", "ms", "p90", "ms"])
        self.assertEqual(lines[1].split(), ["relay", "cellular", "NR", "2", "0", "80", "120"])


if __name__ == "__main__":
    unittest.main()
