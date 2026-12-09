"""The programs Alondra's checks and snapshot tests need besides a toolchain, fetched by Bazel.

Someone who clones the repository installs none of them by hand: Bazel downloads each from its
release page, checks its hash and keeps it in the output base. The tools a person runs are pinned in
pins.json, the one place that names their versions, and `make tools` copies each into the Mac's
cache of pinned tools (README.md). Nothing here is downloaded until something needs it.
"""

load("@bazel_tools//tools/build_defs/repo:http.bzl", "http_archive", "http_file")

def _simpool_env_impl(rctx):
    # A test action has no PATH and its working directory is a runfiles tree: the runner needs the
    # binary's absolute path in the output base, which lives as long as this repository does.
    binary = rctx.path(rctx.attr.binary)
    rctx.file("BUILD.bazel", "exports_files([\"env.bzl\"])\n")
    rctx.file("env.bzl", "SIMPOOL_TEST_ENV = {\"SIMPOOL_BIN\": %s}\n" % repr(str(binary)))

_simpool_env = repository_rule(
    implementation = _simpool_env_impl,
    attrs = {"binary": attr.label(allow_single_file = True, mandatory = True)},
)

def _developer_tools_impl(module_ctx):
    pins = json.decode(module_ctx.read(module_ctx.path(Label("//bazel/env:pins.json"))))

    # simpool leases the iOS simulators the snapshot tests run on.
    http_file(
        name = "simpool_bin",
        downloaded_file_path = "simpool",
        executable = True,
        sha256 = pins["simpool"]["sha256"],
        urls = [pins["simpool"]["url"]],
    )

    # simpool's test runner (`simpool_ios_test_runner`), from the same release as simpool_bin; bump
    # both together. An archive of the commit the tag names, not a git repository: under Bazel 8.4.2,
    # git_repository's strip_prefix leaves absolute symlinks into the output base that fetched it.
    http_archive(
        name = "simpool",
        sha256 = "cca7b3d0d7ff23cf3c2e3f1d32fd7ae4c13556432520d6bd17c7e956cad6f6a0",
        strip_prefix = "simpool-993ec8233acdd514eb72662e05e67dd9eb8b2468/bazel",
        urls = ["https://github.com/bitomule/simpool/archive/993ec8233acdd514eb72662e05e67dd9eb8b2468.tar.gz"],  # v0.35.0
    )
    _simpool_env(name = "simpool_env", binary = "@simpool_bin//file:simpool")

    return module_ctx.extension_metadata(reproducible = True)

developer_tools = module_extension(implementation = _developer_tools_impl)
