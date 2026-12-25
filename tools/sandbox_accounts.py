#!/usr/bin/env python3
# implements: outside-world
"""Connect Claude, and Codex when the Mac has its backend, on a sandbox Mac before its first request
can run."""
import argparse
import json
import urllib.request


def connect(port, providers):
    def settings(method, path, body=None):
        request = urllib.request.Request(
            f"http://127.0.0.1:{port}/settings/accounts{path}?capabilities=provider_accounts",
            method=method,
            data=None if body is None else json.dumps(body).encode(),
            headers={"Content-Type": "application/json"},
        )
        with urllib.request.urlopen(request, timeout=60) as response:
            return json.load(response)

    listing = settings("GET", "")
    config = listing["config"]
    connected = config.get("connected") or []
    config["connected"] = [*connected, *(provider for provider in providers if provider not in connected)]
    settings("PUT", "", {"version": listing["version"], "accounts": config})
    settings("POST", "/check")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("port", type=int)
    parser.add_argument("--codex", action="store_true", help="connect Codex too")
    args = parser.parse_args()
    providers = ["claude", "codex"] if args.codex else ["claude"]
    try:
        connect(args.port, providers)
    except (OSError, ValueError, KeyError) as error:
        names = " and ".join(provider.capitalize() for provider in providers)
        parser.exit(1, f"Could not connect {names} on sandbox port {args.port}: {error}\n")


if __name__ == "__main__":
    main()
