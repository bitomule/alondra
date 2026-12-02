"""What the signing repository exposes, and which of it a build may use."""

def profile_label(profile, available):
    """The label of a provisioning profile, or None when the signing folder has none by that name.

    A Mac that does not sign has no profiles: its builds are unsigned instead of failing to load.
    """
    if profile in available:
        return "@alondra_signing//:" + profile
    return None

def development_entitlements(entitlements, profile, available):
    """The entitlements of a development build, or None when it has no profile to sign with.

    Entitlements name the team through the profile (`$(AppIdentifierPrefix)`): without one they
    cannot be processed, and an unsigned build carries none.
    """
    if profile in available:
        return entitlements
    return None

def distribution_profile_label(profile, available):
    """The label of a distribution profile; a build that lacks it fails when it is built.

    Bazel resolves every branch of a select when it queries a target, so the label must exist on a
    Mac that does not sign. The target that stands in for the profile fails with what is missing.
    """
    if profile in available:
        return "@alondra_signing//:" + profile
    return "@alondra_signing//:missing_" + profile.rsplit(".", 1)[1]

_MISSING_PROFILE = """
genrule(
    name = "missing_{extension}",
    outs = ["missing.{extension}"],
    cmd = "echo 'The signing folder has no distribution profile; put it there (docs/building-from-source.md).' >&2; exit 1",
    visibility = ["//visibility:public"],
)
"""

def signing_build_file(profiles):
    return "exports_files([\"signing.bzl\"] + {})\n".format(repr(profiles)) + "".join([
        _MISSING_PROFILE.format(extension = extension)
        for extension in ["mobileprovision", "provisionprofile"]
    ])

def signing_source(source, profiles, team_line):
    """The signing.bzl of the repository: the user's (or the example's) values and what was found."""
    if not [line for line in source.splitlines() if line.startswith("TEAM_ID")]:
        source += "\n" + team_line() + "\n"
    return source + "\nAVAILABLE_PROFILES = {}\n".format(repr(sorted(profiles)))
