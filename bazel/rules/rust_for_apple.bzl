# implements: spec-help
"""A Rust static library as an app links it.

The apps already link a Rust library built elsewhere, by another version of the compiler, and both hold
Rust's own standard library, with names in common. The linker would keep one of the two for both.
`rust_for_apple` joins one library into one object that shows only the functions it is asked for and
hides every other name.

An app ships the names of what it links, hidden or not, and those of Rust are a third of its size: the
object leaves them out.

The Rust below it compiles for size and from scratch whatever the build says: this repository compiles
its Rust without optimizing (.bazelrc), and an app must not ship that.
"""

load("@apple_support//lib:apple_support.bzl", "apple_support")

MINIMUM_OS_VERSION = "26.0"

def _shipped_impl(_settings, _attr):
    return {
        "//bazel/incremental:incremental": False,
        "@rules_rust//rust/settings:extra_rustc_flags": ["-Copt-level=s"],
    }

_shipped = transition(
    implementation = _shipped_impl,
    inputs = [],
    outputs = ["//bazel/incremental:incremental", "@rules_rust//rust/settings:extra_rustc_flags"],
)

def _rust_for_apple_impl(ctx):
    archive = [file for file in ctx.files.library if file.extension == "a"][0]
    joined = ctx.actions.declare_file(ctx.label.name + ".o")
    exported = ctx.actions.declare_file(ctx.label.name + ".exported")
    library = ctx.actions.declare_file("lib{}.a".format(ctx.label.name))
    ctx.actions.write(exported, "".join(["_{}\n".format(function) for function in ctx.attr.functions]))

    arguments = ctx.actions.args()
    arguments.add_all(["ld", "-r", "-S", "-x", "-arch", "arm64"])
    arguments.add_all(["-platform_version", ctx.attr.platform, MINIMUM_OS_VERSION, MINIMUM_OS_VERSION])
    arguments.add("-exported_symbols_list", exported)
    arguments.add_all(ctx.attr.functions, before_each = "-u", format_each = "_%s")
    arguments.add("-o", joined)
    arguments.add(archive)
    apple_support.run(
        actions = ctx.actions,
        apple_fragment = ctx.fragments.apple,
        arguments = [arguments],
        executable = "/usr/bin/xcrun",
        inputs = [archive, exported],
        mnemonic = "RustForApple",
        outputs = [joined],
        progress_message = "Hiding the names of %{label}",
        xcode_config = ctx.attr._xcode_config[apple_common.XcodeVersionConfig],
    )
    apple_support.run(
        actions = ctx.actions,
        apple_fragment = ctx.fragments.apple,
        arguments = ["libtool", "-static", "-o", library.path, joined.path],
        executable = "/usr/bin/xcrun",
        inputs = [joined],
        mnemonic = "RustForAppleArchive",
        outputs = [library],
        xcode_config = ctx.attr._xcode_config[apple_common.XcodeVersionConfig],
    )
    return [DefaultInfo(files = depset([library]))]

_rust_for_apple = rule(
    implementation = _rust_for_apple_impl,
    attrs = apple_support.action_required_attrs() | {
        "functions": attr.string_list(mandatory = True, doc = "The C functions the app calls."),
        "library": attr.label(mandatory = True, cfg = _shipped, doc = "The Rust static library."),
        "platform": attr.string(mandatory = True, doc = "The platform's name for the linker."),
        "_allowlist_function_transition": attr.label(default = "@bazel_tools//tools/allowlists/function_transition_allowlist"),
    },
    fragments = ["apple"],
)

def rust_for_apple(name, library, functions, **kwargs):
    """Makes `lib<name>.a` of a Rust static library, showing only `functions`.

    Args:
      name: the target.
      library: the Rust static library.
      functions: the C functions it shows.
      **kwargs: the rest, as any rule.
    """
    _rust_for_apple(
        name = name,
        functions = functions,
        library = library,
        platform = select({
            Label("//bazel/rules:ios_simulator"): "ios-simulator",
            "@platforms//os:ios": "ios",
            "@platforms//os:macos": "macos",
        }),
        **kwargs
    )
