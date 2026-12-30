#!/usr/bin/env python3
"""Every literal a SwiftUI view or a feature reducer looks up in an app's Localizable catalog needs a Spanish translation.

The design library's views are checked against both apps' catalogs unless they name its own table.
Feature reducers are checked against the iOS catalog, Mac-named files against the Mac catalog and
the Live Activity's views against its own `LiveActivity` table.
In Spanish a pull request gets a merge: no translation says "fusionar" or "fusión"."""
import json
import re
import sys

BRAND = {"ALONDRA"}
LITERAL = re.compile(
    r'(?<![A-Za-z])(?:Text|Button|Label|Section|navigationTitle|scheduleSection|Toggle|Picker|TextField|Menu|ProgressView|Link'
    r'|help|accessibilityLabel|accessibilityHint|LocalizedStringKey|ContentUnavailableView|Stepper|DatePicker)\(\s*"([^"\\]+)"'
    r'|String\(localized:\s*"([^"\\]+)"'
)


def strings(path):
    return json.load(open(path))["strings"]


def translated(catalog, key):
    return "es" in catalog.get(key, {}).get("localizations", {})


MERGE_IN_SPANISH = re.compile("fusi[oó]n", re.IGNORECASE)


def spanish_values(catalog):
    for key, entry in catalog.items():
        unit = entry.get("localizations", {}).get("es", {})
        for found in re.findall(r'"value":\s*"((?:[^"\\]|\\.)*)"', json.dumps(unit, ensure_ascii=False)):
            yield key, found


def clientFor(source):
    if "/iOSLiveActivity/" in source:
        return "live"
    if "/macOS/" in source or re.search("/Mac[A-Z]", source):
        return "mac"
    if "/iOS/" in source or ("/Features/Sources/" in source and "/ViewsUI/" not in source):
        return "ios"
    return None


def main():
    shared_path, ios_path, mac_path, live_path, *sources = sys.argv[1:]
    shared = strings(shared_path)
    catalogs = {"ios": strings(ios_path), "mac": strings(mac_path)}
    live = strings(live_path)
    missing = []
    for path, catalog in [(shared_path, shared), (ios_path, catalogs["ios"]), (mac_path, catalogs["mac"]), (live_path, live)]:
        for key, value in spanish_values(catalog):
            if MERGE_IN_SPANISH.search(value):
                missing.append(f"{path}: {key!r} says {value!r}: in Spanish it is a merge")
    for source in sources:
        lines = open(source).readlines()
        client = "ios" if lines[:1] == ["#if os(iOS)\n"] else clientFor(source)
        for number, line in enumerate(lines, 1):
            for match in LITERAL.finditer(line):
                key = match.group(1) or match.group(2)
                if key in BRAND or "\\(" in key or not re.search("[A-Za-z]", key):
                    continue
                if "AlondraDesign" in line and translated(shared, key):
                    continue
                if client == "live":
                    if not translated(live, key):
                        missing.append(f"{source}:{number}: {key!r} has no Spanish in the LiveActivity catalog")
                    continue
                for name, catalog in catalogs.items():
                    if client in (None, name) and not translated(catalog, key):
                        missing.append(f"{source}:{number}: {key!r} has no Spanish in the {name} catalog")
    if missing:
        print("\n".join(sorted(set(missing))), file=sys.stderr)
        sys.exit(1)


main()
