"""The signing repository of a Mac without a signing folder."""

load("@bazel_skylib//lib:unittest.bzl", "asserts", "unittest")
load("//signing:profiles.bzl", "development_entitlements", "distribution_profile_label", "profile_label", "signing_build_file", "signing_source")

def _a_profile_that_is_there_has_a_label(ctx):
    env = unittest.begin(ctx)
    label = profile_label("Alondra_Development.mobileprovision", ["Alondra_Development.mobileprovision"])
    asserts.equals(env, "@alondra_signing//:Alondra_Development.mobileprovision", label)
    return unittest.end(env)

def _an_empty_signing_folder_leaves_the_app_unsigned(ctx):
    env = unittest.begin(ctx)
    for profile in [
        "Alondra_Development.mobileprovision",
        "Alondra_NotificationService_Development.mobileprovision",
        "Alondra_LiveActivity_Development.mobileprovision",
    ]:
        asserts.equals(env, None, profile_label(profile, []))
    return unittest.end(env)

def _only_the_missing_profile_is_left_unsigned(ctx):
    env = unittest.begin(ctx)
    asserts.equals(env, None, profile_label("B.mobileprovision", ["A.mobileprovision"]))
    return unittest.end(env)

def _an_empty_signing_folder_exports_only_the_source(ctx):
    env = unittest.begin(ctx)
    asserts.true(env, signing_build_file([]).startswith("exports_files([\"signing.bzl\"] + [])\n"))
    asserts.true(env, signing_build_file(["A.mobileprovision"]).startswith("exports_files([\"signing.bzl\"] + [\"A.mobileprovision\"])\n"))
    return unittest.end(env)

def _an_unsigned_build_carries_no_entitlements(ctx):
    env = unittest.begin(ctx)
    asserts.equals(env, ":entitlements", development_entitlements(":entitlements", "A.mobileprovision", ["A.mobileprovision"]))
    asserts.equals(env, None, development_entitlements(":entitlements", "A.mobileprovision", []))
    return unittest.end(env)

def _a_distribution_profile_that_is_missing_fails_when_built(ctx):
    env = unittest.begin(ctx)
    asserts.equals(env, "@alondra_signing//:A.mobileprovision", distribution_profile_label("A.mobileprovision", ["A.mobileprovision"]))
    asserts.equals(env, "@alondra_signing//:missing_mobileprovision", distribution_profile_label("A.mobileprovision", []))
    asserts.equals(env, "@alondra_signing//:missing_provisionprofile", distribution_profile_label("M.provisionprofile", []))
    build_file = signing_build_file([])
    asserts.true(env, "name = \"missing_mobileprovision\"" in build_file)
    asserts.true(env, "name = \"missing_provisionprofile\"" in build_file)
    return unittest.end(env)

def _the_source_lists_the_profiles_found(ctx):
    env = unittest.begin(ctx)
    source = signing_source("IOS_BUNDLE_ID = \"x\"", ["B.mobileprovision", "A.mobileprovision"], lambda: "TEAM_ID = \"T\"")
    asserts.true(env, "TEAM_ID = \"T\"" in source)
    asserts.true(env, "AVAILABLE_PROFILES = [\"A.mobileprovision\", \"B.mobileprovision\"]" in source)
    empty = signing_source("TEAM_ID = \"T\"", [], lambda: fail("the team is already declared"))
    asserts.true(env, "AVAILABLE_PROFILES = []" in empty)
    return unittest.end(env)

a_profile_is_there_test = unittest.make(_a_profile_that_is_there_has_a_label)
empty_folder_is_unsigned_test = unittest.make(_an_empty_signing_folder_leaves_the_app_unsigned)
missing_profile_is_unsigned_test = unittest.make(_only_the_missing_profile_is_left_unsigned)
empty_folder_exports_source_test = unittest.make(_an_empty_signing_folder_exports_only_the_source)
unsigned_has_no_entitlements_test = unittest.make(_an_unsigned_build_carries_no_entitlements)
missing_distribution_profile_test = unittest.make(_a_distribution_profile_that_is_missing_fails_when_built)
source_lists_profiles_test = unittest.make(_the_source_lists_the_profiles_found)

def signing_profiles_suite(name):
    unittest.suite(
        name,
        a_profile_is_there_test,
        empty_folder_is_unsigned_test,
        missing_profile_is_unsigned_test,
        empty_folder_exports_source_test,
        unsigned_has_no_entitlements_test,
        missing_distribution_profile_test,
        source_lists_profiles_test,
    )
