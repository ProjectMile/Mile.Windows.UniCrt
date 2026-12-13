//! # mile-windows-unicrt
//!
//! Rust integration for [Mile.Windows.UniCrt](https://github.com/ProjectMile/Mile.Windows.UniCrt).
//!
//! Adding this crate to a `*-pc-windows-msvc` crate makes the resulting binary
//! depend directly on `ucrtbase.dll` instead of the `api-ms-win-crt-*.dll`
//! umbrella libraries and `vcruntime140.dll`, producing smaller and simpler
//! import tables.
//!
//! ## Usage
//!
//! Add it to `Cargo.toml`:
//!
//! ```toml
//! [dependencies]
//! mile-windows-unicrt = "0.1"
//! ```
//!
//! That is all. The crate has no runtime API; all of the work happens in its
//! `build.rs`.
//!
//! Because this crate exposes no runtime items, recent Cargo may emit an
//! `unused dependency` warning. Silence it for this crate with either
//! `#[allow(unused_imports)] use mile_windows_unicrt;` at your crate root, or
//! `unused_crate_dependencies = "allow"` under `[lints.rust]` in `Cargo.toml`.
//!
//! ## Feature flags
//!
//! The options of `Mile.UniCrt.targets` are exposed as features, with the same
//! names and defaults as that file:
//!
//! | feature | MSBuild property | default |
//! | --- | --- | --- |
//! | `MileUniCrtEnableSimplifiedBase` | `MileUniCrtEnableSimplifiedBase=true` | on |
//! | `MileUniCrtEnableStaticBase` | `MileUniCrtEnableStaticBase=true` (turns the simplified base off) | off |
//! | `MileUniCrtEnableVcRuntimeWrapper` | `MileUniCrtEnableVcRuntimeWrapper=true` | on |
//! | `MileUniCrtDisableRuntimeDebuggingFeature` | `MileUniCrtDisableRuntimeDebuggingFeature=true` | off |
//! | `MileUniCrtDisableAllFeatures` | `MileUniCrtDisableAllFeatures=true` (nothing is generated or linked) | off |
//!
//! Turning a default feature off requires `default-features = false`, because
//! Cargo cannot subtract features from a dependency that keeps its defaults.
//!
//! ### Keep the default behaviour
//!
//! ```toml
//! [dependencies]
//! mile-windows-unicrt = "0.1"
//! ```
//!
//! Imports `ucrtbase.dll` directly instead of `vcruntime140.dll` plus the
//! `api-ms-win-crt-*.dll` umbrella libraries.
//!
//! ### `MileUniCrtEnableStaticBase`: link the static Universal CRT
//!
//! Replaces the Universal CRT import libraries with the static ones and turns
//! the simplified base off automatically, because the targets document that the
//! two do not work together. The VCRuntime wrapper stays on by default and
//! imports `ucrtbase.dll`, so combine this feature with
//! `default-features = false` and `-C target-feature=+crt-static` to get a
//! binary without any CRT DLL dependency.
//!
//! ```toml
//! [dependencies]
//! mile-windows-unicrt = { version = "0.1", features = ["MileUniCrtEnableStaticBase"] }
//! ```
//!
//! ### `MileUniCrtEnableVcRuntimeWrapper`: keep or drop the VCRuntime redirect
//!
//! The wrapper is on by default. Turn it off (together with
//! `default-features = false`) when the binary must still run on Windows 10
//! Build 18363 or earlier, where `ucrtbase.dll` does not export the
//! `vcruntime140.dll` / `vcruntime140_1.dll` entry points:
//!
//! ```toml
//! [dependencies]
//! mile-windows-unicrt = { version = "0.1", default-features = false, features = ["MileUniCrtEnableSimplifiedBase"] }
//! ```
//!
//! ### `MileUniCrtDisableRuntimeDebuggingFeature`: debug binaries against `ucrtbase.dll`
//!
//! Makes the debug configuration depend on `ucrtbase.dll` instead of
//! `ucrtbased.dll`. Rust links the release CRT, so this mostly affects the
//! `ucrtd.lib` / `libucrtd.lib` pairs that the targets also generate:
//!
//! ```toml
//! [dependencies]
//! mile-windows-unicrt = { version = "0.1", features = ["MileUniCrtDisableRuntimeDebuggingFeature"] }
//! ```
//!
//! ### `MileUniCrtDisableAllFeatures`: opt out again
//!
//! Generates nothing and registers no link-search path, i.e. the crate behaves
//! exactly as if it were not a dependency. Useful to switch the integration off
//! from a feature of your own crate, or to compare the resulting import tables:
//!
//! ```toml
//! [dependencies]
//! mile-windows-unicrt = { version = "0.1", features = ["MileUniCrtDisableAllFeatures"] }
//! ```
//!
//! ### Selecting features from the command line
//!
//! Features of a dependency are normally selected in `Cargo.toml`
//! (`cargo add mile-windows-unicrt --features MileUniCrtEnableStaticBase`). They can also be
//! enabled for a single build with `--features` when the crate itself is the
//! package being built, for example its example:
//!
//! ```text
//! cargo run --example hello --features MileUniCrtEnableStaticBase --target x86_64-pc-windows-msvc
//! ```
//!
//! ## How it works
//!
//! The rules that generate the replacement import libraries live in
//! `Mile.UniCrt.targets` only: this crate does not reimplement them, so there is
//! a single source of truth. At build time, for `windows-msvc` targets only, the
//! build script:
//!
//! 1. Locates `Mile.UniCrt.targets` (next to this crate in a checkout of this
//!    repository, from the `Mile.Windows.UniCrt` NuGet package in the global
//!    packages folder, or from `MILE_UNICRT_MSBUILD_DIR`).
//! 2. Writes a throw-away MSBuild project into `OUT_DIR` that imports that
//!    targets file and points it at `OUT_DIR`, and runs it from a Visual Studio
//!    developer environment (`vcvarsall.bat`) so `lib.exe`, `WindowsSdkDir` and
//!    `VCToolsInstallDir` are available exactly as in `BuildAllTargets.cmd`.
//! 3. Runs the `MileUniCrtGenerateLibraries` target, which produces
//!    `ucrt.lib` / `libucrt.lib` / `vcruntime.lib` / `libvcruntime.lib` in
//!    `OUT_DIR\lib`, and emits `cargo:rustc-link-search=native` for it.
//!
//! rustc links the real `msvcrt.lib` (which provides the CRT startup objects and
//! pulls in `vcruntime.lib` / `ucrt.lib` through a `.drectve`); because link.exe
//! searches `/LIBPATH` directories (which Cargo translates
//! `rustc-link-search` into) before the `LIB` environment variable, the linker
//! resolves those two from `OUT_DIR`, picking up the `ucrtbase.dll`-redirecting
//! versions. `msvcrt.lib` itself is intentionally not replaced — shadowing it
//! would drop the startup objects (`mainCRTStartup`, `_fltused`, `__chkstk`, …)
//! and break the link.
//!
//! ## Requirements
//!
//! Visual Studio (or the Build Tools) with the *Desktop development with C++*
//! workload and the Windows 10/11 SDK, i.e. the same requirements as building
//! this repository with `BuildAllTargets.cmd`.
//!
//! ## Supported targets
//!
//! * `x86_64-pc-windows-msvc`
//! * `i686-pc-windows-msvc`
//! * `aarch64-pc-windows-msvc`
//! * `arm64ec-pc-windows-msvc`
//!
//! ARM64EC has no import-library directory of its own: both the Windows SDK and
//! the MSVC CRT ship hybrid ARM64X libraries under `arm64`. As in
//! `Mile.UniCrt.targets`, the ARM64 input libraries are combined into
//! `MachineARM64X` output libraries covering both halves.
//!
//! On any other target the build script is a no-op, so depending on this crate
//! from a cross-platform library is harmless.

#![no_std]
