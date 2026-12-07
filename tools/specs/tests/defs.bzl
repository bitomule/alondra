"""The test that loads the generator's example output with the spec engine library: the only place
under tools/specs that names the engine, so the generator itself stays free of it."""

load("//bazel/rules:rust_test.bzl", "low_opt_rust_test")

def example_loads_test(name):
    low_opt_rust_test(
        name = name,
        size = "small",
        srcs = ["tests/loads.rs"],
        crate_root = "tests/loads.rs",
        data = native.glob(["tests/fixtures/example/**"]),
        edition = "2024",
        deps = ["//crates/spec-engine:spec_engine"],
    )
