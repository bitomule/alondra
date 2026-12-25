"""A test that is built with Rust optimized whatever the test run's flags are.

`.bazelrc` compiles the Rust of tests at opt-level 0, which compiles and links faster; a test that
counts the instructions or the memory of optimized code cannot measure it there."""

RUSTC_FLAGS = "@rules_rust//rust/settings:extra_rustc_flags"

def _opt_transition_impl(_settings, _attr):
    return {"//command_line_option:compilation_mode": "opt", RUSTC_FLAGS: []}

_opt_transition = transition(
    implementation = _opt_transition_impl,
    inputs = [],
    outputs = ["//command_line_option:compilation_mode", RUSTC_FLAGS],
)

def _opt_test_impl(ctx):
    built = ctx.attr.test[0]
    executable = ctx.actions.declare_file(ctx.label.name)
    ctx.actions.symlink(
        output = executable,
        target_file = built[DefaultInfo].files_to_run.executable,
        is_executable = True,
    )
    runfiles = ctx.runfiles(files = [executable]).merge(built[DefaultInfo].default_runfiles)
    providers = [DefaultInfo(executable = executable, runfiles = runfiles)]
    if RunEnvironmentInfo in built:
        providers.append(built[RunEnvironmentInfo])
    return providers

opt_test = rule(
    implementation = _opt_test_impl,
    attrs = {
        "test": attr.label(cfg = _opt_transition, executable = True, mandatory = True),
        "_allowlist_function_transition": attr.label(default = "@bazel_tools//tools/allowlists/function_transition_allowlist"),
    },
    test = True,
)

def opt_test_of(test_rule, name, size = None, timeout = None, args = None, tags = None, **kwargs):
    """`test_rule(name = ..., **kwargs)` built at -c opt, run as `name` with its size, timeout, args and tags."""
    test_rule(name = name + "_at_opt", tags = ["manual"], **kwargs)
    opt_test(name = name, test = ":" + name + "_at_opt", size = size, timeout = timeout, args = args, tags = tags)
