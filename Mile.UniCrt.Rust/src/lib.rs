//! # mile-windows-unicrt
//!
//! A Rust port of the build-time integration of
//! [Mile.Windows.UniCrt](https://github.com/ProjectMile/Mile.Windows.UniCrt).
//!
//! Adding this crate as a dependency of a `*-pc-windows-msvc` crate makes the
//! resulting binary depend directly on `ucrtbase.dll` instead of the
//! `api-ms-win-crt-*.dll` umbrella libraries and `vcruntime140.dll`, producing
//! smaller and simpler import tables.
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
//! `build.rs`, which generates replacement import libraries and registers their
//! output directory as a native link-search path so the linker picks them up
//! before the system CRT import libraries.
//!
//! Because this crate exposes no runtime items, recent Cargo may emit an
//! `unused dependency` warning. Silence it for this crate with either
//! `#[allow(unused_imports)] use mile_windows_unicrt;` at your crate root, or
//! `unused_crate_dependencies = "allow"` under `[lints.rust]` in `Cargo.toml`.
//!
//! ## What it does
//!
//! At build time, for `windows-msvc` targets only, the build script:
//!
//! 1. Locates the installed MSVC toolchain (`lib.exe`) and the Windows SDK / VC
//!    Runtime import libraries (`ucrt.lib`, `vcruntime.lib`, `libvcruntime.lib`)
//!    for the target architecture.
//! 2. Parses `ucrt.lib` to enumerate every symbol it imports and writes a
//!    `.def` file that re-exports all of them from `ucrtbase.dll` (the
//!    *Simplified Base* feature).
//! 3. Parses `vcruntime.lib`, filters the symbols imported from
//!    `vcruntime140.dll` / `vcruntime140_1.dll`, and writes a `.def` that
//!    re-exports them from `ucrtbase.dll` (the *VcRuntime Wrapper* feature).
//!    The static VC Runtime object files that are not exported by any DLL
//!    (`c11_atomic_support`, `locks`, `softmemtag`, `telemetry`,
//!    `winapi_thunks`, `threads`, …) are extracted from `libvcruntime.lib` and
//!    merged in.
//! 4. Produces `ucrt.lib` / `libucrt.lib` / `vcruntime.lib` /
//!    `libvcruntime.lib` in `OUT_DIR` and emits
//!    `cargo:rustc-link-search=native=OUT_DIR`.
//!
//! rustc links the real `msvcrt.lib` (which provides the CRT startup objects
//! and pulls in `vcruntime.lib` / `ucrt.lib` through a `.drectve`); because
//! link.exe searches `/LIBPATH` directories (which Cargo translates
//! `rustc-link-search` into) before the `LIB` environment variable, the linker
//! resolves those two from `OUT_DIR`, picking up the `ucrtbase.dll`-redirecting
//! versions. `msvcrt.lib` itself is intentionally not replaced — shadowing it
//! would drop the startup objects (`mainCRTStartup`, `_fltused`, `__chkstk`, …)
//! and break the link.
//!
//! ## Supported targets
//!
//! * `x86_64-pc-windows-msvc`
//! * `i686-pc-windows-msvc`
//! * `aarch64-pc-windows-msvc`
//! * `arm64ec-pc-windows-msvc`
//!
//! ARM64EC has no import-library directory of its own: both the Windows SDK and
//! the MSVC CRT ship hybrid ARM64X libraries under `arm64`, with an extra
//! ARM64EC symbol table (`/<ECSYMBOLS>/`). The build script therefore emits
//! `*.Arm64EC.def` alongside the native ARM64 definitions and invokes `lib.exe`
//! with `/DEF:<ec>` plus `/DEFARM64NATIVE:<native>` and `/MACHINE:ARM64X`, so
//! the generated libraries cover both halves — the same approach
//! `Mile.UniCrt.targets` takes.
//!
//! On any other target the build script is a no-op, so depending on this crate
//! from a cross-platform library is harmless.
//!
//! This crate intentionally does not implement the *Static Base* and
//! *Disable Runtime Debugging Feature* options, because Rust does not use the
//! static or debug variants of the Microsoft CRT by default.

#![no_std]
