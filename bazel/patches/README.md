# Patches to Bazel modules

`MODULE.bazel` applies these with `single_version_override`. Each one names why it exists; drop it
when the module it patches does the same by itself.

- `rules_swift_package_manager_swift_6_4.patch`: raises the Swift Package Manager the Swift
  packages are read with from 5.4 to 6.4. The pinned packages declare Swift tools 6.4; an older
  toolchain falls back to their manifests for Swift 6.0 to 6.3, which still depend on
  `xctest-dynamic-overlay` (the former name of `swift-issue-reporting`), and the generated
  repositories then point at `@swiftpkg_xctest_dynamic_overlay`, which `MODULE.bazel` does not
  declare. With the patch the fetch fails and names the Swift it found. Bazel never caches a failed
  fetch, so selecting Xcode 27 fixes the next build, while a repository generated with the older
  Swift would have been kept after the switch.
