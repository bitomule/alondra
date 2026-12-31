#!/usr/bin/env python3
"""The iPhone app can be open in several windows, upright and on either side.

Argument: the Info.plist the app is built with."""
import plistlib
import sys

ORIENTATIONS = {
    "UIInterfaceOrientationPortrait",
    "UIInterfaceOrientationLandscapeLeft",
    "UIInterfaceOrientationLandscapeRight",
}


# spec: iphone-duo/two-windows/alondra-can-be-open-in-two-windows
def test_the_app_can_be_open_in_two_windows(path):
    with open(path, "rb") as handle:
        info = plistlib.load(handle)
    failures = []
    if info.get("UIApplicationSceneManifest", {}).get("UIApplicationSupportsMultipleScenes") is not True:
        failures.append(f"{path} allows only one window")
    missing = ORIENTATIONS - set(info.get("UISupportedInterfaceOrientations", []))
    if missing:
        failures.append(f"{path} does not allow {sorted(missing)}")
    return failures


if __name__ == "__main__":
    problems = test_the_app_can_be_open_in_two_windows(sys.argv[1])
    print("\n".join(problems), file=sys.stderr)
    sys.exit(1 if problems else 0)
